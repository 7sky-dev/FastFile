//! Optional zstd compression of file chunks (negotiated in OFFER/ACCEPT, see `docs/PROTOCOL.md`).
//!
//! Most of what people send (photos, videos, archives) is already compressed, so compressing
//! blindly would only burn CPU. The sender skips files that look compressed by name, and gives
//! up on a file after a few chunks that did not shrink, trying again now and then in case the
//! content changes (disk images, tarballs).

use crate::constants::CHUNK_SIZE;
use crate::error::{Error, Result};

/// The only algorithm defined so far. Offered by name, so others can be added later.
pub const ZSTD: &str = "zstd";

/// Fast level: on a LAN the link, not the ratio, is what we save time on.
const LEVEL: i32 = 1;
/// A compressed chunk is only sent if it saves at least 1/8 of the bytes.
const MIN_SAVING_DIVISOR: usize = 8;
/// Chunks smaller than this are sent as they are: the frame header would eat the gain.
const MIN_CHUNK: usize = 512;
/// Consecutive chunks that did not shrink before we stop trying for a while.
const MAX_MISSES: u32 = 3;
/// After giving up, the chunks sent as they are before trying again.
const RETRY_AFTER: u32 = 64;

/// Extensions of formats that are compressed already.
const COMPRESSED_EXTENSIONS: &[&str] = &[
    "7z", "aac", "apk", "avi", "avif", "br", "bz2", "cab", "deb", "dmg", "docx", "epub", "flac", "gif", "gz", "heic",
    "heif", "iso", "jar", "jpeg", "jpg", "jxl", "lz", "lz4", "lzma", "m4a", "m4v", "mkv", "mov", "mp3", "mp4", "msi",
    "odp", "ods", "odt", "ogg", "opus", "png", "pptx", "rar", "rpm", "tgz", "txz", "webm", "webp", "whl", "xlsx", "xz",
    "zip", "zst",
];

/// Decides, file by file, which chunks are worth compressing, from how the previous ones did.
pub(crate) struct Heuristics {
    misses: u32,
    skipped: u32,
}

impl Heuristics {
    pub(crate) fn new() -> Self {
        Self { misses: 0, skipped: 0 }
    }

    /// Resets for the next file.
    pub(crate) fn start_file(&mut self, name: &str) {
        self.misses = if looks_compressed(name) { MAX_MISSES } else { 0 };
        self.skipped = 0;
    }

    /// Whether to try compressing the next chunk, of `len` bytes.
    pub(crate) fn should_try(&mut self, len: usize) -> bool {
        if len < MIN_CHUNK {
            return false;
        }
        if self.misses >= MAX_MISSES {
            self.skipped += 1;
            if self.skipped < RETRY_AFTER {
                return false;
            }
            self.skipped = 0;
            self.misses = MAX_MISSES - 1; // One more miss and we skip again.
        }
        true
    }

    /// How a chunk we tried did (results may arrive a few chunks late).
    pub(crate) fn record(&mut self, shrank: bool) {
        self.misses = if shrank { 0 } else { self.misses + 1 };
    }
}

thread_local! {
    // A compression context is costly to set up, so each thread keeps one.
    static COMPRESSOR: std::cell::RefCell<Option<zstd::bulk::Compressor<'static>>> =
        const { std::cell::RefCell::new(None) };
}

/// The chunk as one zstd frame, or `None` if that would not save enough to be worth it.
/// CPU-bound: run it on a blocking thread.
pub(crate) fn compress(chunk: &[u8]) -> Option<Vec<u8>> {
    let limit = chunk.len() - chunk.len() / MIN_SAVING_DIVISOR;
    let mut output = Vec::with_capacity(limit);
    COMPRESSOR.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = zstd::bulk::Compressor::new(LEVEL).ok();
        }
        // A chunk that does not fit in `limit` fails fast instead of being compressed in full.
        slot.as_mut()?.compress_to_buffer(chunk, &mut output).ok()
    })?;
    Some(output)
}

/// Decompresses one chunk. Anything that would grow past [`CHUNK_SIZE`] is rejected, so a
/// small frame cannot make us allocate a lot of memory.
pub(crate) fn decompress(compressed: &[u8]) -> Result<Vec<u8>> {
    let chunk = zstd::bulk::decompress(compressed, CHUNK_SIZE)
        .map_err(|error| Error::violation(format!("invalid compressed chunk: {error}")))?;
    if chunk.is_empty() {
        return Err(Error::violation("empty compressed chunk"));
    }
    Ok(chunk)
}

fn looks_compressed(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| COMPRESSED_EXTENSIONS.iter().any(|known| known.eq_ignore_ascii_case(extension)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(len: usize) -> Vec<u8> {
        b"FastFile sends files over the local network. ".iter().copied().cycle().take(len).collect()
    }

    #[test]
    fn text_round_trips_much_smaller() {
        let chunk = text(CHUNK_SIZE);
        let compressed = compress(&chunk).expect("text compresses");
        assert!(compressed.len() < chunk.len() / 10);
        assert_eq!(decompress(&compressed).unwrap(), chunk);
        let random: Vec<u8> = (0..32).flat_map(|_| crate::crypto::random_bytes::<4096>()).collect();
        assert!(compress(&random).is_none());
    }

    #[test]
    fn known_compressed_formats_and_tiny_chunks_are_not_even_tried() {
        let mut heuristics = Heuristics::new();
        heuristics.start_file("holiday.JPG");
        assert!(!heuristics.should_try(CHUNK_SIZE));
        heuristics.start_file("tiny.txt");
        assert!(!heuristics.should_try(100));
        assert!(heuristics.should_try(CHUNK_SIZE));
    }

    #[test]
    fn gives_up_on_incompressible_data_and_retries_later() {
        let mut heuristics = Heuristics::new();
        heuristics.start_file("disk.img");
        for _ in 0..MAX_MISSES {
            assert!(heuristics.should_try(CHUNK_SIZE));
            heuristics.record(false);
        }
        for _ in 1..RETRY_AFTER {
            assert!(!heuristics.should_try(CHUNK_SIZE));
        }
        assert!(heuristics.should_try(CHUNK_SIZE));
        heuristics.record(true);
        assert!(heuristics.should_try(CHUNK_SIZE));
    }

    #[test]
    fn rejects_oversized_or_invalid_input() {
        let mut compressor = zstd::bulk::Compressor::new(LEVEL).unwrap();
        let bomb = compressor.compress(&vec![0u8; CHUNK_SIZE + 1]).unwrap();
        assert!(decompress(&bomb).is_err());
        assert!(decompress(b"definitely not zstd").is_err());
        assert!(decompress(&compressor.compress(&[]).unwrap()).is_err());
    }
}
