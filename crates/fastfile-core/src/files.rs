//! Reading files to send, and safely writing files we receive.

use std::collections::HashSet;
use std::future::Future;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use sha2::Digest;
use tokio::fs::{self, File, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufWriter};

use crate::constants::{CHUNK_SIZE, PROTOCOL_LABEL};
use crate::crypto::{Fingerprint, Hasher, sha256};
use crate::error::{Error, Result};
use crate::messages::{FileMeta, is_deceptive};

/// A file to send. Its content is streamed; it is never loaded into memory.
#[derive(Debug, Clone)]
pub struct FileSource {
    /// Where it is read from (informational when the file was opened for us).
    pub path: PathBuf,
    /// Name announced to the receiver. For files inside a sent folder this is a relative path
    /// with `/` separators, e.g. `Holiday/day 1/beach.jpg`.
    pub name: String,
    pub size: u64,
    /// Modification time in milliseconds since the Unix epoch, if the platform reports one.
    pub modified: Option<u64>,
    /// An already open file, for sources that have no usable path (an Android content URI).
    opened: Option<Arc<std::fs::File>>,
}

impl FileSource {
    pub async fn from_path(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let metadata = fs::metadata(path).await?;
        if !metadata.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{} is not a file", path.display()),
            )
            .into());
        }
        let name = path.file_name().map_or_else(|| "file".into(), |name| name.to_string_lossy().into_owned());
        Ok(Self {
            path: path.to_owned(),
            name,
            size: metadata.len(),
            modified: modified_millis(&metadata),
            opened: None,
        })
    }

    /// A file the platform opened for us, e.g. from a content URI on Android, where apps get
    /// a file descriptor rather than a path. `name` is what the receiver will see.
    pub fn from_open_file(file: std::fs::File, name: &str, origin: impl Into<PathBuf>) -> Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            path: origin.into(),
            name: name.to_owned(),
            size: metadata.len(),
            modified: modified_millis(&metadata),
            opened: Some(Arc::new(file)),
        })
    }

    /// Opens the content for reading, positioned at the start.
    pub(crate) async fn open(&self) -> Result<File> {
        match &self.opened {
            Some(file) => {
                let mut file = File::from_std(file.try_clone()?);
                file.seek(SeekFrom::Start(0)).await?;
                Ok(file)
            }
            None => Ok(File::open(&self.path).await?),
        }
    }

    /// Reads the whole content on the calling (blocking) thread, if it is at most `limit` bytes.
    ///
    /// An already open file is read at explicit offsets: its position is shared with every
    /// clone, so moving it here could disturb a transfer reading the same file.
    pub(crate) fn read_whole(&self, limit: u64) -> std::io::Result<Vec<u8>> {
        if self.size > limit {
            return Err(std::io::Error::new(std::io::ErrorKind::FileTooLarge, "too large"));
        }
        if let Some(file) = &self.opened {
            return read_at_start(file, self.size);
        }
        let bytes = std::fs::read(&self.path)?;
        if bytes.len() as u64 > limit {
            return Err(std::io::Error::new(std::io::ErrorKind::FileTooLarge, "too large"));
        }
        Ok(bytes)
    }

    /// Expands files and folders into the list of files to send. Folders are walked recursively
    /// (symbolic links are skipped) and keep their structure through relative names.
    pub async fn collect(paths: &[PathBuf]) -> Result<Vec<Self>> {
        let mut sources = Vec::new();
        for path in paths {
            if fs::metadata(path).await?.is_dir() {
                let root = path.file_name().map_or_else(|| "folder".into(), |name| name.to_string_lossy().into_owned());
                collect_folder(path, &root, &mut sources).await?;
            } else {
                sources.push(Self::from_path(path).await?);
            }
        }
        Ok(sources)
    }
}

fn modified_millis(metadata: &std::fs::Metadata) -> Option<u64> {
    let since_epoch = metadata.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    u64::try_from(since_epoch.as_millis()).ok()
}

async fn collect_folder(root: &Path, root_name: &str, sources: &mut Vec<FileSource>) -> Result<()> {
    let mut pending = vec![(root.to_owned(), root_name.to_owned())];
    while let Some((directory, prefix)) = pending.pop() {
        let mut entries = fs::read_dir(&directory).await?;
        let mut children = Vec::new();
        while let Some(entry) = entries.next_entry().await? {
            children.push(entry);
        }
        children.sort_by_key(tokio::fs::DirEntry::file_name);
        for entry in children {
            let file_type = entry.file_type().await?;
            let name = format!("{prefix}/{}", entry.file_name().to_string_lossy());
            if file_type.is_dir() {
                pending.push((entry.path(), name));
            } else if file_type.is_file() {
                let metadata = entry.metadata().await?;
                sources.push(FileSource {
                    path: entry.path(),
                    name,
                    size: metadata.len(),
                    modified: modified_millis(&metadata),
                    opened: None,
                });
            }
        }
    }
    Ok(())
}

/// Where received bytes go. Implementations must only make the file visible in `commit`,
/// after its integrity was verified.
pub trait FileSink: Send {
    fn write(&mut self, chunk: &[u8]) -> impl Future<Output = Result<()>> + Send;
    /// Finalises the file and returns where it ended up.
    fn commit(self) -> impl Future<Output = Result<PathBuf>> + Send;
    /// Discards everything written so far.
    fn abort(self) -> impl Future<Output = ()> + Send;
    /// Stops writing but keeps what arrived, so a later transfer can resume it.
    /// Sinks that cannot resume discard it, like [`FileSink::abort`].
    fn keep(self) -> impl Future<Output = ()> + Send;
}

pub trait SinkFactory: Send + Sync {
    type Sink: FileSink;

    /// How many bytes of `file` were kept under `resume_key` by an earlier, interrupted transfer.
    fn kept_bytes(&self, file: &FileMeta, resume_key: &str) -> impl Future<Output = u64> + Send;

    /// Opens a sink for `file`.
    ///
    /// With a `resume_key`, the sink continues the kept partial file after its first `offset`
    /// bytes (at most [`SinkFactory::kept_bytes`]), and the returned hasher has already consumed
    /// them. Without one, `offset` must be 0 and the sink starts empty.
    fn create(
        &self,
        file: &FileMeta,
        resume_key: Option<&str>,
        offset: u64,
    ) -> impl Future<Output = Result<(Self::Sink, Hasher)>> + Send;
}

/// Identifies a partial file across transfers: the same sender offering a file with the same
/// name, size and modification time continues where it stopped. `None` if the sender does not
/// support resuming (it sent no modification time).
pub fn resume_key(sender: &Fingerprint, file: &FileMeta) -> Option<String> {
    let modified = file.modified?;
    let input = format!("{PROTOCOL_LABEL}/resume\0{sender}\0{}\0{}\0{modified}", file.name, file.size);
    Some(hex::encode(&sha256(input.as_bytes())[..8]))
}

const PART_EXTENSION: &str = "fastfile-part";

/// Saves received files into one directory.
///
/// Data goes to a hidden `.part` file first; only after the SHA-256 check is it renamed to its
/// sanitised final name, never overwriting an existing file (`report (1).pdf` instead).
/// A partial file that can be resumed is kept when the transfer is interrupted (see
/// [`remove_stale_parts`]); anything else that fails leaves nothing behind.
#[derive(Debug, Clone)]
pub struct DirectorySinkFactory {
    directory: PathBuf,
}

impl DirectorySinkFactory {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self { directory: directory.into() }
    }

    /// The sanitised folder and file name for `file`. Folders arrive as relative names; every
    /// segment is sanitised, so the result always stays inside the download directory.
    fn target(&self, file: &FileMeta) -> (PathBuf, String) {
        let (folders, name) = sanitize_relative_path(&file.name);
        let directory = folders.iter().fold(self.directory.clone(), |path, folder| path.join(folder));
        (directory, name)
    }
}

fn part_path(directory: &Path, name: &str, tag: &str) -> PathBuf {
    directory.join(format!(".{name}.{tag}.{PART_EXTENSION}"))
}

impl SinkFactory for DirectorySinkFactory {
    type Sink = DirectorySink;

    async fn kept_bytes(&self, file: &FileMeta, resume_key: &str) -> u64 {
        let (directory, name) = self.target(file);
        match fs::metadata(part_path(&directory, &name, resume_key)).await {
            // A part longer than the file cannot be ours: it will be overwritten.
            Ok(metadata) if metadata.is_file() && metadata.len() <= file.size => metadata.len(),
            _ => 0,
        }
    }

    async fn create(&self, file: &FileMeta, resume_key: Option<&str>, offset: u64) -> Result<(DirectorySink, Hasher)> {
        let (directory, name) = self.target(file);
        fs::create_dir_all(&directory).await?;
        let mut hasher = Hasher::new();
        let (handle, temp_path, claim) = if let Some(key) = resume_key {
            let temp_path = part_path(&directory, &name, key);
            let claim = PartClaim::take(&temp_path)?;
            let mut handle =
                OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&temp_path).await?;
            let kept = handle.metadata().await?.len();
            if kept < offset {
                return Err(Error::Io(std::io::Error::other(format!("the partial copy of {name} disappeared"))));
            }
            handle.set_len(offset).await?;
            hash_prefix(&mut handle, offset, &mut hasher).await?;
            (handle, temp_path, Some(claim))
        } else {
            assert_eq!(offset, 0, "only resumable sinks start at an offset");
            let temp_path = part_path(&directory, &name, &hex::encode(crate::crypto::random_bytes::<4>()));
            let handle = OpenOptions::new().write(true).create_new(true).open(&temp_path).await?;
            (handle, temp_path, None)
        };
        let sink = DirectorySink {
            // Big buffers make big writes; a small file needs no more than its size.
            file: Some(BufWriter::with_capacity(write_buffer_size(file.size - offset), handle)),
            temp_path,
            directory,
            name,
            claim,
        };
        Ok((sink, hasher))
    }
}

fn write_buffer_size(remaining: u64) -> usize {
    usize::try_from(remaining).unwrap_or(usize::MAX).clamp(8 * 1024, 1024 * 1024)
}

/// Feeds the first `length` bytes of `file` into `hasher`, leaving the cursor right after them.
pub(crate) async fn hash_prefix(file: &mut File, length: u64, hasher: &mut Hasher) -> Result<()> {
    file.seek(SeekFrom::Start(0)).await?;
    let mut buffer = vec![0u8; CHUNK_SIZE];
    let mut remaining = length;
    while remaining > 0 {
        let want = usize::try_from(remaining).unwrap_or(usize::MAX).min(buffer.len());
        let read = file.read(&mut buffer[..want]).await?;
        if read == 0 {
            return Err(Error::Io(std::io::ErrorKind::UnexpectedEof.into()));
        }
        hasher.update(&buffer[..read]);
        remaining -= read as u64;
    }
    Ok(())
}

/// Partial files being written right now, so two transfers never write the same one.
static PARTS_IN_USE: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);

#[derive(Debug)]
struct PartClaim(PathBuf);

impl PartClaim {
    fn take(path: &Path) -> Result<Self> {
        let mut in_use = PARTS_IN_USE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if in_use.insert(path.to_owned()) {
            Ok(Self(path.to_owned()))
        } else {
            Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "this file is already being received",
            )))
        }
    }
}

impl Drop for PartClaim {
    fn drop(&mut self) {
        PARTS_IN_USE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.0);
    }
}

#[derive(Debug)]
pub struct DirectorySink {
    file: Option<BufWriter<File>>,
    temp_path: PathBuf,
    directory: PathBuf,
    name: String,
    /// Set for resumable sinks.
    claim: Option<PartClaim>,
}

impl FileSink for DirectorySink {
    async fn write(&mut self, chunk: &[u8]) -> Result<()> {
        let file = self.file.as_mut().expect("sink is open until commit or abort");
        file.write_all(chunk).await?;
        Ok(())
    }

    async fn commit(mut self) -> Result<PathBuf> {
        let mut file = self.file.take().expect("sink is open");
        // No fsync, like a browser's downloads: it costs a disk round trip per file (tens of ms
        // on Windows), which with thousands of photos would dominate the transfer. The file was
        // verified before it gets its name; only a power cut in the next seconds could lose it.
        file.flush().await?;
        drop(file);
        let final_path = reserve_free_name(&self.directory, &self.name).await?;
        fs::rename(&self.temp_path, &final_path).await?;
        mark_as_downloaded(&final_path).await;
        Ok(final_path)
    }

    async fn abort(mut self) {
        drop(self.file.take());
        let _ = fs::remove_file(&self.temp_path).await;
    }

    async fn keep(mut self) {
        let Some(mut file) = self.file.take() else { return };
        if self.claim.is_none() || file.flush().await.is_err() {
            drop(file);
            let _ = fs::remove_file(&self.temp_path).await;
        }
    }
}

impl Drop for DirectorySink {
    fn drop(&mut self) {
        // Neither committed nor aborted, e.g. the task was dropped. A resumable part keeps what
        // reached the disk (always a prefix of the file); any other part is removed.
        if self.file.take().is_some() && self.claim.is_none() {
            let _ = std::fs::remove_file(&self.temp_path);
        }
    }
}

/// Tags a received file as coming from another computer ("Mark of the Web"), like a browser
/// does with downloads, so Windows SmartScreen and Office warn before running or opening it.
/// Best effort: file systems without alternate data streams (FAT, network drives) skip it.
#[cfg(windows)]
async fn mark_as_downloaded(path: &Path) {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    let _ = fs::write(PathBuf::from(stream), "[ZoneTransfer]\r\nZoneId=3\r\n").await;
}

/// Other systems have no equivalent that applies to every app.
#[cfg(not(windows))]
#[allow(clippy::unused_async)]
async fn mark_as_downloaded(_path: &Path) {}

/// Deletes partial files under `directory` that were last written more than `max_age` ago.
/// Interrupted transfers keep their partial files so they can be resumed; this bounds how long.
/// Runs synchronously: call it from a blocking task.
pub fn remove_stale_parts(directory: &Path, max_age: Duration) -> usize {
    const MAX_DEPTH: usize = 8;
    let mut removed = 0;
    let mut pending = vec![(directory.to_owned(), 0)];
    while let Some((folder, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else { continue };
            let path = entry.path();
            if file_type.is_dir() && depth < MAX_DEPTH {
                pending.push((path, depth + 1));
            } else if file_type.is_file()
                && path.extension().is_some_and(|extension| extension == PART_EXTENSION)
                && entry
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > max_age))
                && !PARTS_IN_USE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&path)
                && std::fs::remove_file(&path).is_ok()
            {
                removed += 1;
            }
        }
    }
    removed
}

/// Atomically claims the first free `name`, `name (1)`, … by creating it exclusively.
async fn reserve_free_name(directory: &Path, name: &str) -> Result<PathBuf> {
    for attempt in 0..10_000 {
        let candidate = directory.join(numbered_file_name(name, attempt));
        match OpenOptions::new().write(true).create_new(true).open(&candidate).await {
            Ok(_) => return Ok(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(Error::Io(std::io::Error::other(format!("no free file name for {name}"))))
}

const MAX_NAME_LENGTH: usize = 200;
const MAX_FOLDER_DEPTH: usize = 32;

/// Splits a relative path chosen by the sender into safe folder names and a safe file name.
/// `..`, `.`, empty segments and absolute prefixes are dropped, so nothing can escape.
pub fn sanitize_relative_path(path: &str) -> (Vec<String>, String) {
    let mut segments: Vec<&str> =
        path.split(['/', '\\']).filter(|segment| !matches!(segment.trim(), "" | "." | "..")).collect();
    let file = segments.pop().map_or_else(|| "file".to_owned(), sanitize_file_name);
    let folders = segments
        .into_iter()
        .filter(|segment| !segment.ends_with(':')) // `C:` drive prefixes
        .map(sanitize_file_name)
        .take(MAX_FOLDER_DEPTH)
        .collect();
    (folders, file)
}

/// Turns a file name chosen by a remote peer into one that is safe to create locally.
///
/// Never trust the sender: `../../.bashrc`, `C:\Windows\x`, `NUL` or control characters must
/// not let a peer write outside the download folder or break the file system.
pub fn sanitize_file_name(name: &str) -> String {
    let last_segment = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let replaced: String =
        last_segment.chars().map(|c| if is_deceptive(c) || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    // Windows silently strips trailing dots and spaces.
    let mut safe = replaced.trim().trim_end_matches(['.', ' ']).to_owned();
    if safe.is_empty() || safe.chars().all(|c| c == '.') {
        safe = "file".into();
    }
    if is_windows_reserved(&safe) {
        safe.insert(0, '_');
    }
    truncate_keeping_extension(&safe, MAX_NAME_LENGTH)
}

fn is_windows_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().to_ascii_lowercase();
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || ((stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit())
}

fn truncate_keeping_extension(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_owned();
    }
    let extension = name.rfind('.').filter(|&dot| dot > 0 && name.len() - dot <= 16).map_or("", |dot| &name[dot..]);
    let keep = max_chars - extension.chars().count();
    name.chars().take(keep).collect::<String>() + extension
}

/// `photo.jpg` → `photo (1).jpg`.
pub fn numbered_file_name(name: &str, attempt: u32) -> String {
    if attempt == 0 {
        return name.to_owned();
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => format!("{} ({attempt}){}", &name[..dot], &name[dot..]),
        _ => format!("{name} ({attempt})"),
    }
}

#[cfg(unix)]
fn read_at_start(file: &std::fs::File, size: u64) -> std::io::Result<Vec<u8>> {
    use std::os::unix::fs::FileExt;
    let mut bytes = vec![0; usize::try_from(size).map_err(std::io::Error::other)?];
    file.read_exact_at(&mut bytes, 0)?;
    Ok(bytes)
}

/// Open files only come from Android content URIs; elsewhere this is never reached.
#[cfg(not(unix))]
fn read_at_start(_file: &std::fs::File, _size: u64) -> std::io::Result<Vec<u8>> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "reading an open file at an offset"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bidi_controls_cannot_disguise_a_name() {
        // "photo<RLO>gpj.exe" is shown as "photoexe.jpg" by bidi-aware text rendering.
        assert_eq!(sanitize_file_name("photo\u{202e}gpj.exe"), "photo_gpj.exe");
        assert_eq!(sanitize_file_name("a\u{2067}b\u{200f}.txt"), "a_b_.txt");
    }

    #[test]
    fn sanitizes_hostile_names() {
        for (input, expected) in [
            ("report.pdf", "report.pdf"),
            ("../../etc/passwd", "passwd"),
            (r"..\..\Windows\win.ini", "win.ini"),
            ("/absolute/path.txt", "path.txt"),
            ("..", "file"),
            ("", "file"),
            ("CON", "_CON"),
            ("nul.txt", "_nul.txt"),
            ("COM1.log", "_COM1.log"),
            ("computer.txt", "computer.txt"),
            (r#"a<b>c:d"e|f?g*h.txt"#, "a_b_c_d_e_f_g_h.txt"),
            ("bell\u{7}.txt", "bell_.txt"),
            ("trailing dots...", "trailing dots"),
            ("zażółć gęślą jaźń.txt", "zażółć gęślą jaźń.txt"),
        ] {
            assert_eq!(sanitize_file_name(input), expected, "input {input:?}");
        }
    }

    #[test]
    fn relative_paths_never_escape_the_download_folder() {
        let split = |path| sanitize_relative_path(path);
        assert_eq!(split("Holiday/day 1/beach.jpg"), (vec!["Holiday".into(), "day 1".into()], "beach.jpg".into()));
        assert_eq!(split("../../etc/passwd"), (vec!["etc".into()], "passwd".into()));
        assert_eq!(split(r"C:\Windows\System32\x.dll"), (vec!["Windows".into(), "System32".into()], "x.dll".into()));
        assert_eq!(split("/abs/./CON/file"), (vec!["abs".into(), "_CON".into()], "file".into()));
        assert_eq!(split("a/../.."), (vec![], "a".into()));
        assert_eq!(split(""), (vec![], "file".into()));
    }

    #[tokio::test]
    async fn folders_are_expanded_with_relative_names() {
        let root = tempfile::tempdir().unwrap();
        let album = root.path().join("Album");
        std::fs::create_dir_all(album.join("2024")).unwrap();
        std::fs::write(album.join("cover.jpg"), b"1").unwrap();
        std::fs::write(album.join("2024/a.jpg"), b"22").unwrap();
        let single = root.path().join("notes.txt");
        std::fs::write(&single, b"333").unwrap();

        let sources = FileSource::collect(&[album, single]).await.unwrap();
        let mut names: Vec<_> = sources.iter().map(|s| (s.name.as_str(), s.size)).collect();
        names.sort_unstable();
        assert_eq!(names, [("Album/2024/a.jpg", 2), ("Album/cover.jpg", 1), ("notes.txt", 3)]);
    }

    #[test]
    fn truncates_long_names_but_keeps_the_extension() {
        let name = sanitize_file_name(&format!("{}.tar.gz", "x".repeat(500)));
        assert_eq!(name.chars().count(), MAX_NAME_LENGTH);
        assert_eq!(std::path::Path::new(&name).extension().unwrap(), "gz");
    }

    fn meta(name: &str, size: u64) -> FileMeta {
        FileMeta { index: 0, name: name.into(), size, mime_type: None, modified: Some(1_700_000_000_000) }
    }

    #[tokio::test]
    async fn a_kept_partial_file_is_continued_and_rehashed() {
        let root = tempfile::tempdir().unwrap();
        let factory = DirectorySinkFactory::new(root.path());
        let file = meta("Album/song.flac", 10);
        let key = "0123456789abcdef";
        assert_eq!(factory.kept_bytes(&file, key).await, 0);

        let (mut sink, _) = factory.create(&file, Some(key), 0).await.unwrap();
        sink.write(b"hello").await.unwrap();
        sink.keep().await;
        assert_eq!(factory.kept_bytes(&file, key).await, 5);

        // Resuming from fewer bytes than kept drops the rest.
        let (mut sink, hasher) = factory.create(&file, Some(key), 4).await.unwrap();
        assert_eq!(hasher.finalize().as_slice(), sha256(b"hell"));
        sink.write(b"o world").await.unwrap();
        let path = sink.commit().await.unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"hello world");
        assert_eq!(factory.kept_bytes(&file, key).await, 0);
    }

    #[tokio::test]
    async fn a_partial_file_is_written_by_one_transfer_at_a_time() {
        let root = tempfile::tempdir().unwrap();
        let factory = DirectorySinkFactory::new(root.path());
        let file = meta("a.bin", 10);
        let (first, _) = factory.create(&file, Some("feedfacefeedface"), 0).await.unwrap();
        assert!(factory.create(&file, Some("feedfacefeedface"), 0).await.is_err());
        first.abort().await;
        assert!(factory.create(&file, Some("feedfacefeedface"), 0).await.is_ok());
    }

    #[test]
    fn the_resume_key_depends_on_sender_and_file() {
        let alice = Fingerprint::of(&[1; 32]);
        let bob = Fingerprint::of(&[2; 32]);
        let file = meta("a.bin", 10);
        let key = resume_key(&alice, &file).unwrap();
        assert_eq!(key.len(), 16);
        assert_ne!(Some(&key), resume_key(&bob, &file).as_ref());
        assert_ne!(Some(&key), resume_key(&alice, &FileMeta { size: 11, ..file.clone() }).as_ref());
        assert_ne!(Some(&key), resume_key(&alice, &FileMeta { modified: Some(1), ..file.clone() }).as_ref());
        assert_eq!(resume_key(&alice, &FileMeta { modified: None, ..file }), None, "old senders cannot resume");
    }

    #[test]
    fn only_old_partial_files_are_removed() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("Album");
        std::fs::create_dir(&nested).unwrap();
        let old = nested.join(".a.jpg.0011223344556677.fastfile-part");
        let fresh = root.path().join(".b.jpg.8899aabbccddeeff.fastfile-part");
        let regular = root.path().join("old-photo.jpg");
        for path in [&old, &fresh, &regular] {
            std::fs::write(path, b"x").unwrap();
        }
        let eight_days_ago = SystemTime::now() - Duration::from_hours(8 * 24);
        for path in [&old, &regular] {
            std::fs::File::options().write(true).open(path).unwrap().set_modified(eight_days_ago).unwrap();
        }

        assert_eq!(remove_stale_parts(root.path(), Duration::from_hours(7 * 24)), 1);
        assert!(!old.exists());
        assert!(fresh.exists() && regular.exists());
    }

    #[test]
    fn numbers_duplicates_before_the_extension() {
        assert_eq!(numbered_file_name("photo.jpg", 0), "photo.jpg");
        assert_eq!(numbered_file_name("photo.jpg", 2), "photo (2).jpg");
        assert_eq!(numbered_file_name("README", 1), "README (1)");
        assert_eq!(numbered_file_name(".env", 1), ".env (1)");
    }
}
