//! End-to-end transfers between two `FastFile` engines over real TCP on loopback.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fastfile_core::crypto::{random_bytes, sha256};
use fastfile_core::files::FileSource;
use fastfile_core::home::Home;
use fastfile_core::messages::DeviceType;
use fastfile_core::service::local_device;
use fastfile_core::{Decision, Error, Event, FastFile, FastFileConfig, IncomingRequest, ReceiveResult, SendRequest};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_util::sync::CancellationToken;

struct Setup {
    _root: tempfile::TempDir,
    root: PathBuf,
    downloads: PathBuf,
    receiver: FastFile,
    receiver_events: UnboundedReceiver<Event>,
    sender: FastFile,
    address: SocketAddr,
}

async fn setup<F>(decide: F) -> Setup
where
    F: Fn(IncomingRequest) -> Decision + Send + Sync + 'static,
{
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    let downloads = root.join("downloads");
    // A random discovery port keeps tests off the real network's FastFile devices.
    let discovery_port = 40_000 + u16::from_be_bytes(random_bytes()) % 20_000;
    let config = |name: &str, downloads: &Path| FastFileConfig {
        home: Home::new(root.join(name)),
        discovery_port,
        ..FastFileConfig::new(local_device(Some(name.into()), DeviceType::Desktop), downloads)
    };
    let (receiver, receiver_events) =
        FastFile::new(config("receiver", &downloads), move |request| std::future::ready(decide(request)))
            .await
            .unwrap();
    let (sender, _) =
        FastFile::new(config("sender", &root.join("unused")), |_| async { Decision::Reject("send-only".into()) })
            .await
            .unwrap();
    let port = receiver.start().await.unwrap();
    Setup {
        _root: temp,
        root,
        downloads,
        receiver,
        receiver_events,
        sender,
        address: (Ipv4Addr::LOCALHOST, port).into(),
    }
}

impl Setup {
    async fn request(&self, paths: Vec<PathBuf>) -> SendRequest {
        let files = FileSource::collect(&paths).await.unwrap();
        SendRequest {
            address: self.address,
            expected_fingerprint: Some(self.receiver.fingerprint().clone()),
            files,
            text: None,
        }
    }

    async fn write(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.root.join(name);
        tokio::fs::write(&path, content).await.unwrap();
        path
    }

    /// The receiver's final event for the current transfer.
    async fn outcome(&mut self) -> Event {
        loop {
            let event =
                tokio::time::timeout(Duration::from_secs(10), self.receiver_events.recv()).await.unwrap().unwrap();
            if matches!(event, Event::ReceiveCompleted { .. } | Event::ReceiveFailed { .. }) {
                return event;
            }
        }
    }
}

fn random_content(size: usize) -> Vec<u8> {
    let mut content = vec![0u8; size];
    for chunk in content.chunks_mut(32) {
        let block: [u8; 32] = random_bytes();
        chunk.copy_from_slice(&block[..chunk.len()]);
    }
    content
}

async fn accept_peer(_: fastfile_core::handshake::PeerIdentity, _: String) -> bool {
    true
}

#[tokio::test]
async fn a_file_arrives_byte_for_byte_identical() {
    let seen: Arc<Mutex<Option<IncomingRequest>>> = Arc::default();
    let seen_by_receiver = Arc::clone(&seen);
    let mut setup = setup(move |request| {
        *seen_by_receiver.lock().unwrap() = Some(request);
        Decision::Accept
    })
    .await;
    let content = random_content(8 * 1024 * 1024 + 123); // Not a multiple of the chunk size.
    let source = setup.write("video.mp4", &content).await;

    let sender_sas = Arc::new(Mutex::new(String::new()));
    let sas_slot = Arc::clone(&sender_sas);
    let mut last_progress = None;
    let summary = setup
        .sender
        .send(
            setup.request(vec![source]).await,
            |_, sas| async move {
                *sas_slot.lock().unwrap() = sas;
                true
            },
            &CancellationToken::new(),
            |_| {},
            |progress| last_progress = Some(progress),
        )
        .await
        .unwrap();
    assert!(matches!(setup.outcome().await, Event::ReceiveCompleted { result: ReceiveResult::Completed { .. }, .. }));

    assert_eq!(summary.files[0].sha256, hex::encode(sha256(&content)));
    assert_eq!(tokio::fs::read(setup.downloads.join("video.mp4")).await.unwrap(), content);
    let request = seen.lock().unwrap().clone().unwrap();
    assert!(!request.trusted);
    assert_eq!(request.sas, *sender_sas.lock().unwrap(), "both screens show the same code");
    assert_eq!(request.transfer.files[0].size, content.len() as u64);
    assert_eq!(last_progress.unwrap().transferred_bytes, content.len() as u64);
    assert_eq!(list(&setup.downloads).await, ["video.mp4"], "no temporary files are left behind");
}

#[tokio::test]
async fn compressible_and_incompressible_data_arrive_intact() {
    let mut setup = setup(|_| Decision::Accept).await;
    let text: Vec<u8> = b"2026-12-19 INFO request handled in 12 ms\n".iter().copied().cycle().take(3 << 20).collect();
    // Text, then noise (compression gives up), then text again (it tries again and wins).
    let mixed = [&text[..], &random_content(10 << 20), &text[..]].concat();
    let sources = vec![
        setup.write("server.log", &text).await,
        setup.write("disk.img", &mixed).await,
        setup.write("looks-like.png", &text[..1000]).await,
        setup.write("tiny.txt", b"hi").await,
    ];
    let mut last_progress = None;
    let summary = setup
        .sender
        .send(
            setup.request(sources.clone()).await,
            accept_peer,
            &CancellationToken::new(),
            |_| {},
            |progress| last_progress = Some(progress),
        )
        .await
        .unwrap();
    setup.outcome().await;
    for source in &sources {
        let name = source.file_name().unwrap();
        let received = tokio::fs::read(setup.downloads.join(name)).await.unwrap();
        assert!(received == tokio::fs::read(source).await.unwrap(), "{name:?} differs");
    }
    // Progress counts the file bytes, not the (smaller) compressed ones.
    assert_eq!(last_progress.unwrap().transferred_bytes, summary.total_bytes);
}

#[tokio::test]
async fn a_text_arrives_alone_or_with_files() {
    let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
    let seen_by_receiver = Arc::clone(&seen);
    let mut setup = setup(move |request| {
        seen_by_receiver.lock().unwrap().push(request.transfer.has_details);
        Decision::Accept
    })
    .await;

    let link = "https://example.com/zażółć?x=1".to_owned();
    let mut request = setup.request(vec![]).await;
    request.text = Some(link.clone());
    let summary = setup.sender.send(request, accept_peer, &CancellationToken::new(), |_| {}, |_| {}).await.unwrap();
    assert_eq!(summary.files.len(), 0);
    match setup.outcome().await {
        Event::ReceiveCompleted { result: ReceiveResult::Completed { text, files, .. }, .. } => {
            assert_eq!(text.as_deref(), Some(link.as_str()));
            assert_eq!(files.len(), 0);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(!setup.downloads.exists(), "a text alone writes nothing to disk");

    let source = setup.write("notes.txt", b"notes").await;
    let mut request = setup.request(vec![source]).await;
    request.text = Some("see the attached notes".into());
    setup.sender.send(request, accept_peer, &CancellationToken::new(), |_| {}, |_| {}).await.unwrap();
    assert!(matches!(
        setup.outcome().await,
        Event::ReceiveCompleted { result: ReceiveResult::Completed { text: Some(_), ref files, .. }, .. } if files.len() == 1
    ));
    assert_eq!(*seen.lock().unwrap(), [true, true], "the text follows the offer in DETAILS");

    let error =
        setup.sender.send(setup.request(vec![]).await, accept_peer, &CancellationToken::new(), |_| {}, |_| {}).await;
    assert!(error.is_err(), "nothing to send");
}

#[tokio::test]
async fn photos_have_previews_that_a_new_device_sees_only_after_the_code_is_confirmed() {
    let mut setup = setup(|request| {
        assert!(request.transfer.has_details);
        Decision::Accept
    })
    .await;
    let photo = image::RgbImage::from_fn(640, 480, |x, y| image::Rgb([x as u8, y as u8, 200]));
    let mut png = std::io::Cursor::new(Vec::new());
    photo.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let sources = vec![
        setup.write("notes.txt", b"not a photo").await,
        setup.write("photo.png", png.get_ref()).await,
        setup.write("broken.jpg", b"not really a jpeg").await,
    ];

    let confirmed_at = Arc::new(Mutex::new(None));
    let confirmed = Arc::clone(&confirmed_at);
    let confirm = move |_, _| async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        *confirmed.lock().unwrap() = Some(std::time::Instant::now());
        true
    };
    let request = setup.request(sources).await;
    let cancel = CancellationToken::new();
    let sending = setup.sender.send(request, confirm, &cancel, |_| {}, |_| {});
    let events = async {
        let mut details = None;
        loop {
            match setup.receiver_events.recv().await.unwrap() {
                Event::IncomingDetails { details: received, .. } => {
                    details = Some((std::time::Instant::now(), received));
                }
                Event::ReceiveCompleted { .. } => return details,
                Event::ReceiveFailed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
    };
    let both = Box::pin(tokio::time::timeout(Duration::from_secs(10), async { tokio::join!(sending, events) }));
    let (summary, details) = both.await.unwrap();
    summary.unwrap();
    let (arrived, details) = details.expect("the details arrived");
    assert!(arrived >= confirmed_at.lock().unwrap().unwrap(), "previews reached a new device before confirmation");
    assert_eq!(details.text, None);
    let indices: Vec<u32> = details.previews.iter().map(|preview| preview.file_index).collect();
    assert_eq!(indices, [1], "only the photo that decodes has a preview");
    let thumbnail = image::load_from_memory(&details.previews[0].bytes().unwrap()).unwrap();
    assert_eq!((thumbnail.width(), thumbnail.height()), (256, 192));
}

#[tokio::test]
async fn paired_devices_are_remembered_and_files_never_overwritten() {
    let trusted_flags: Arc<Mutex<Vec<bool>>> = Arc::default();
    let flags = Arc::clone(&trusted_flags);
    let mut setup = setup(move |request| {
        flags.lock().unwrap().push(request.trusted);
        Decision::Accept
    })
    .await;
    let source = setup.write("notes.txt", b"hello").await;
    let confirmations = Arc::new(Mutex::new(0));

    for _ in 0..2 {
        let counter = Arc::clone(&confirmations);
        let confirm = |_, _| async move {
            *counter.lock().unwrap() += 1;
            true
        };
        setup
            .sender
            .send(setup.request(vec![source.clone()]).await, confirm, &CancellationToken::new(), |_| {}, |_| {})
            .await
            .unwrap();
        setup.outcome().await;
    }

    assert_eq!(*trusted_flags.lock().unwrap(), [false, true]);
    assert_eq!(*confirmations.lock().unwrap(), 1, "the second time the receiver is already trusted");
    assert_eq!(list(&setup.downloads).await, ["notes (1).txt", "notes.txt"]);
}

#[tokio::test]
async fn several_files_go_in_one_transfer() {
    let mut setup = setup(|_| Decision::Accept).await;
    let mut paths = Vec::new();
    for (name, size) in [("a.bin", 300_000), ("b.bin", 600_000), ("empty.bin", 0)] {
        paths.push(setup.write(name, &random_content(size)).await);
    }
    let summary = setup
        .sender
        .send(setup.request(paths.clone()).await, accept_peer, &CancellationToken::new(), |_| {}, |_| {})
        .await
        .unwrap();
    setup.outcome().await;
    assert_eq!(summary.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["a.bin", "b.bin", "empty.bin"]);
    for path in paths {
        let received = tokio::fs::read(setup.downloads.join(path.file_name().unwrap())).await.unwrap();
        assert_eq!(received, tokio::fs::read(&path).await.unwrap());
    }
}

#[tokio::test]
async fn a_folder_keeps_its_structure() {
    let mut setup = setup(|_| Decision::Accept).await;
    let album = setup.root.join("Album");
    tokio::fs::create_dir_all(album.join("2024/summer")).await.unwrap();
    tokio::fs::write(album.join("cover.jpg"), b"cover").await.unwrap();
    tokio::fs::write(album.join("2024/summer/beach.jpg"), random_content(200_000)).await.unwrap();

    let summary = setup
        .sender
        .send(setup.request(vec![album.clone()]).await, accept_peer, &CancellationToken::new(), |_| {}, |_| {})
        .await
        .unwrap();
    setup.outcome().await;
    assert_eq!(summary.files.len(), 2);
    for relative in ["cover.jpg", "2024/summer/beach.jpg"] {
        let received = tokio::fs::read(setup.downloads.join("Album").join(relative)).await.unwrap();
        assert_eq!(received, tokio::fs::read(album.join(relative)).await.unwrap(), "{relative}");
    }
}

#[tokio::test]
async fn a_rejection_reaches_the_sender_and_nothing_is_written() {
    let mut setup = setup(|_| Decision::Reject("Not now".into())).await;
    let source = setup.write("x.txt", b"x").await;
    let error = setup
        .sender
        .send(setup.request(vec![source]).await, accept_peer, &CancellationToken::new(), |_| {}, |_| {})
        .await;
    assert!(matches!(&error, Err(Error::Rejected(reason)) if reason == "Not now"), "{error:?}");
    assert!(matches!(setup.outcome().await, Event::ReceiveCompleted { result: ReceiveResult::Rejected { .. }, .. }));
    assert!(!setup.downloads.exists());
}

#[tokio::test]
async fn nothing_is_sent_if_the_pairing_code_is_not_confirmed() {
    let mut setup = setup(|_| Decision::Accept).await;
    let source = setup.write("secret.txt", b"secret").await;
    let error = setup
        .sender
        .send(setup.request(vec![source]).await, |_, _| async { false }, &CancellationToken::new(), |_| {}, |_| {})
        .await;
    assert!(matches!(error, Err(Error::AuthenticationFailed(_))), "{error:?}");
    assert!(matches!(setup.outcome().await, Event::ReceiveFailed { .. }));
    assert!(!setup.downloads.exists());
}

#[tokio::test]
async fn the_receiver_sees_the_pairing_code_while_the_sender_is_comparing_it() {
    // The code to compare with is on the receiver's offer screen, so the offer must arrive there
    // before the sender's user answers. Here the sender only confirms once the receiver has it.
    let (shown, seen) = tokio::sync::oneshot::channel::<String>();
    let shown = Mutex::new(Some(shown));
    let mut setup = setup(move |request| {
        assert!(!request.trusted);
        if let Some(shown) = shown.lock().unwrap().take() {
            let _ = shown.send(request.sas.clone());
        }
        Decision::Accept
    })
    .await;
    let source = setup.write("photo.jpg", &random_bytes::<4096>()).await;
    let confirm = |_, sas: String| async move {
        let on_receiver = tokio::time::timeout(Duration::from_secs(5), seen).await;
        on_receiver.expect("the receiver never got the offer").unwrap() == sas
    };
    let summary = setup
        .sender
        .send(setup.request(vec![source.clone()]).await, confirm, &CancellationToken::new(), |_| {}, |_| {})
        .await
        .unwrap();
    assert_eq!(summary.files.len(), 1);
    assert!(matches!(setup.outcome().await, Event::ReceiveCompleted { result: ReceiveResult::Completed { .. }, .. }));
    assert!(setup.sender.home().is_trusted(setup.receiver.fingerprint()).await.unwrap());
}

#[tokio::test]
async fn hundreds_of_small_files_stream_without_waiting_for_each() {
    // More files than the sender may leave unconfirmed, so confirmations must flow while data
    // is still arriving (a receiver that only confirmed between files would deadlock here).
    let mut setup = setup(|_| Decision::Accept).await;
    let folder = setup.root.join("photos");
    std::fs::create_dir(&folder).unwrap();
    for i in 0..300 {
        std::fs::write(folder.join(format!("IMG_{i:04}.jpg")), random_bytes::<512>()).unwrap();
    }
    let summary = tokio::time::timeout(
        Duration::from_secs(20),
        setup.sender.send(setup.request(vec![folder]).await, accept_peer, &CancellationToken::new(), |_| {}, |_| {}),
    )
    .await
    .expect("the transfer stalled")
    .unwrap();
    assert_eq!(summary.files.len(), 300);
    match setup.outcome().await {
        Event::ReceiveCompleted { result: ReceiveResult::Completed { files, .. }, .. } => {
            assert_eq!(files.len(), 300);
            for file in &files {
                let path = file.path.as_ref().unwrap();
                assert_eq!(hex::encode(sha256(&std::fs::read(path).unwrap())), file.sha256);
            }
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// Starts sending `source` and cancels on the sender's side after a few megabytes.
async fn send_and_interrupt(setup: &mut Setup, source: &Path) {
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    let error = setup
        .sender
        .send(
            setup.request(vec![source.to_owned()]).await,
            accept_peer,
            &cancel,
            |_| {},
            move |progress| {
                if progress.transferred_bytes > 4 * 1024 * 1024 {
                    trigger.cancel();
                }
            },
        )
        .await;
    assert!(matches!(error, Err(Error::Cancelled(_))), "{error:?}");
    match setup.outcome().await {
        Event::ReceiveFailed { error, .. } => assert!(error.contains("sender cancelled"), "{error}"),
        other => panic!("unexpected {other:?}"),
    }
}

/// Size of the single hidden partial file in `directory`, if there is one.
async fn partial_file_size(directory: &Path) -> Option<u64> {
    let names = list(directory).await;
    assert!(names.len() <= 1, "{names:?}");
    let name = names.first()?;
    assert!(name.starts_with('.') && name.ends_with(".fastfile-part"), "{name}");
    Some(tokio::fs::metadata(directory.join(name)).await.unwrap().len())
}

#[tokio::test]
async fn an_interrupted_transfer_resumes_where_it_stopped() {
    let resumable: Arc<Mutex<Vec<u64>>> = Arc::default();
    let seen = Arc::clone(&resumable);
    let mut setup = setup(move |request| {
        seen.lock().unwrap().push(request.transfer.resumable_bytes);
        Decision::Accept
    })
    .await;
    let content = random_content(64 * 1024 * 1024 + 7);
    let source = setup.write("big.bin", &content).await;

    send_and_interrupt(&mut setup, &source).await;
    let kept = partial_file_size(&setup.downloads).await.expect("the partial file is kept");
    assert!(kept > 0 && kept < content.len() as u64, "kept {kept} bytes");

    let mut first_progress = None;
    let summary = setup
        .sender
        .send(
            setup.request(vec![source]).await,
            accept_peer,
            &CancellationToken::new(),
            |_| {},
            |progress| {
                first_progress.get_or_insert(progress);
            },
        )
        .await
        .unwrap();
    match setup.outcome().await {
        Event::ReceiveCompleted { result: ReceiveResult::Completed { resumed_bytes, .. }, .. } => {
            assert_eq!(resumed_bytes, kept);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(summary.resumed_bytes, kept, "only the rest was sent");
    assert_eq!(first_progress.unwrap().transferred_bytes, kept, "progress starts at the resumed point");
    assert_eq!(*resumable.lock().unwrap(), [0, kept], "the second request said it can resume");
    assert_eq!(summary.files[0].sha256, hex::encode(sha256(&content)));
    assert_eq!(tokio::fs::read(setup.downloads.join("big.bin")).await.unwrap(), content);
    assert_eq!(list(&setup.downloads).await, ["big.bin"], "the partial file became the file");
}

#[tokio::test]
async fn a_lost_connection_keeps_the_partial_file_for_later() {
    let mut setup = setup(|_| Decision::Accept).await;
    let content = random_content(64 * 1024 * 1024);
    let source = setup.write("big.bin", &content).await;

    // The sending app disappears mid-transfer, without saying goodbye.
    let halfway = Arc::new(tokio::sync::Notify::new());
    let reached = Arc::clone(&halfway);
    let sender = setup.sender.clone();
    let request = setup.request(vec![source.clone()]).await;
    let task = tokio::spawn(async move {
        sender
            .send(
                request,
                accept_peer,
                &CancellationToken::new(),
                |_| {},
                move |progress| {
                    if progress.transferred_bytes > 4 * 1024 * 1024 {
                        reached.notify_one();
                    }
                },
            )
            .await
    });
    halfway.notified().await;
    task.abort();
    assert!(matches!(setup.outcome().await, Event::ReceiveFailed { .. }));
    let kept = partial_file_size(&setup.downloads).await.expect("the partial file is kept");

    let summary = setup
        .sender
        .send(setup.request(vec![source]).await, accept_peer, &CancellationToken::new(), |_| {}, |_| {})
        .await
        .unwrap();
    assert!(matches!(setup.outcome().await, Event::ReceiveCompleted { .. }));
    assert_eq!(summary.resumed_bytes, kept);
    assert_eq!(tokio::fs::read(setup.downloads.join("big.bin")).await.unwrap(), content);
}

#[tokio::test]
async fn a_modified_file_is_sent_again_from_the_start() {
    let mut setup = setup(|_| Decision::Accept).await;
    let source = setup.write("big.bin", &random_content(64 * 1024 * 1024)).await;
    send_and_interrupt(&mut setup, &source).await;

    // Same name and size, new content and modification time: a different file.
    tokio::time::sleep(Duration::from_millis(20)).await;
    let content = random_content(64 * 1024 * 1024);
    tokio::fs::write(&source, &content).await.unwrap();
    let summary = setup
        .sender
        .send(setup.request(vec![source]).await, accept_peer, &CancellationToken::new(), |_| {}, |_| {})
        .await
        .unwrap();
    assert!(matches!(setup.outcome().await, Event::ReceiveCompleted { .. }));
    assert_eq!(summary.resumed_bytes, 0);
    assert_eq!(tokio::fs::read(setup.downloads.join("big.bin")).await.unwrap(), content);
}

#[tokio::test]
async fn a_resume_that_does_not_match_is_caught_and_discarded() {
    let mut setup = setup(|_| Decision::Accept).await;
    let source = setup.write("big.bin", &random_content(64 * 1024 * 1024)).await;
    let modified = std::fs::metadata(&source).unwrap().modified().unwrap();
    send_and_interrupt(&mut setup, &source).await;

    // New content but the old modification time: the resume key matches, the bytes do not.
    let content = random_content(64 * 1024 * 1024);
    std::fs::write(&source, &content).unwrap();
    std::fs::File::options().write(true).open(&source).unwrap().set_modified(modified).unwrap();
    let error = setup
        .sender
        .send(setup.request(vec![source.clone()]).await, accept_peer, &CancellationToken::new(), |_| {}, |_| {})
        .await;
    assert!(matches!(error, Err(Error::IntegrityCheckFailed(_))), "{error:?}");
    assert!(matches!(setup.outcome().await, Event::ReceiveFailed { .. }));
    assert_eq!(list(&setup.downloads).await.len(), 0, "the bad partial file was deleted");

    // So the next attempt starts over and succeeds.
    let summary = setup
        .sender
        .send(setup.request(vec![source]).await, accept_peer, &CancellationToken::new(), |_| {}, |_| {})
        .await
        .unwrap();
    assert!(matches!(setup.outcome().await, Event::ReceiveCompleted { .. }));
    assert_eq!(summary.resumed_bytes, 0);
    assert_eq!(tokio::fs::read(setup.downloads.join("big.bin")).await.unwrap(), content);
}

#[tokio::test]
async fn cancelling_on_the_receiver_deletes_the_partial_file() {
    let transfer_id: Arc<Mutex<String>> = Arc::default();
    let id_slot = Arc::clone(&transfer_id);
    let mut setup = setup(move |request| {
        *id_slot.lock().unwrap() = request.transfer.transfer_id;
        Decision::Accept
    })
    .await;
    let source = setup.write("big.bin", &random_content(64 * 1024 * 1024)).await;
    let receiver = setup.receiver.clone();
    let mut cancelled = false;
    let error = setup
        .sender
        .send(
            setup.request(vec![source]).await,
            accept_peer,
            &CancellationToken::new(),
            |_| {},
            move |progress| {
                if progress.transferred_bytes > 4 * 1024 * 1024 && !cancelled {
                    cancelled = receiver.cancel_receive(&transfer_id.lock().unwrap());
                }
            },
        )
        .await;
    assert!(matches!(error, Err(Error::PeerCancelled { .. })), "{error:?}");
    assert!(matches!(setup.outcome().await, Event::ReceiveFailed { .. }));
    assert_eq!(partial_file_size(&setup.downloads).await, None, "the user did not want it");
}

#[tokio::test]
async fn devices_find_each_other_over_multicast() {
    let mut setup = setup(|_| Decision::Accept).await;
    setup.sender.browse().await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while setup.sender.peers().await.is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let peers = setup.sender.peers().await;
    assert_eq!(peers.len(), 1, "the receiver was discovered");
    assert_eq!(&peers[0].fingerprint, setup.receiver.fingerprint());
    assert_eq!(peers[0].device.alias, "receiver");

    // Browsing devices stay invisible to others.
    while let Ok(event) = setup.receiver_events.try_recv() {
        assert!(!matches!(event, Event::PeerFound(_)), "the browser should not be announced");
    }
    setup.receiver.stop().await;
}

async fn list(directory: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let mut entries = tokio::fs::read_dir(directory).await.unwrap();
    while let Some(entry) = entries.next_entry().await.unwrap() {
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    names
}

#[tokio::test]
async fn two_transfers_are_received_at_the_same_time() {
    // The decision waits until both offers have arrived, so the transfers must overlap.
    let arrived = Arc::new(tokio::sync::Barrier::new(2));
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    let discovery_port = 40_000 + u16::from_be_bytes(random_bytes()) % 20_000;
    let config = |name: &str| FastFileConfig {
        home: Home::new(root.join(name)),
        discovery_port,
        ..FastFileConfig::new(local_device(Some(name.into()), DeviceType::Desktop), root.join(name).join("in"))
    };
    let barrier = Arc::clone(&arrived);
    let (receiver, _events) = FastFile::new(config("receiver"), move |_| {
        let barrier = Arc::clone(&barrier);
        async move {
            barrier.wait().await;
            Decision::Accept
        }
    })
    .await
    .unwrap();
    let port = receiver.start().await.unwrap();
    let reject = |_| async { Decision::Reject("send-only".into()) };
    let (first, _) = FastFile::new(config("first"), reject).await.unwrap();
    let (second, _) = FastFile::new(config("second"), reject).await.unwrap();

    let send = |engine: &FastFile, name: &str| {
        let engine = engine.clone();
        let path = root.join(name);
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        async move {
            tokio::fs::write(&path, random_content(256 * 1024)).await.unwrap();
            let request = SendRequest {
                address,
                expected_fingerprint: None,
                files: FileSource::collect(&[path]).await.unwrap(),
                text: None,
            };
            engine.send(request, accept_peer, &CancellationToken::new(), |_| {}, |_| {}).await
        }
    };
    let (a, b) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(Box::pin(send(&first, "a.bin")), Box::pin(send(&second, "b.bin")))
    })
    .await
    .expect("both transfers finish (none was turned away)");
    a.unwrap();
    b.unwrap();
    let downloads = receiver.download_directory();
    assert!(downloads.join("a.bin").exists() && downloads.join("b.bin").exists());
}

#[tokio::test]
async fn a_new_download_folder_applies_to_the_next_transfer() {
    let mut setup = setup(|_| Decision::Accept).await;
    let elsewhere = setup.root.join("elsewhere");
    setup.receiver.update(Some("  Renamed  ".into()), Some(elsewhere.clone())).await.unwrap();
    assert_eq!(setup.receiver.device().alias, "Renamed");

    let source = setup.write("note.txt", b"hello").await;
    let request = setup.request(vec![source]).await;
    setup.sender.send(request, accept_peer, &CancellationToken::new(), |_| {}, |_| {}).await.unwrap();
    assert!(matches!(setup.outcome().await, Event::ReceiveCompleted { .. }));
    assert_eq!(tokio::fs::read(elsewhere.join("note.txt")).await.unwrap(), b"hello");
}

#[tokio::test]
async fn scanning_the_qr_code_pairs_both_devices_without_a_code() {
    let mut setup = setup(|request| {
        assert!(request.trusted, "after QR pairing no code is shown");
        Decision::Accept
    })
    .await;
    let mut invite = setup.receiver.invite().await.unwrap();
    // The QR code lists the LAN addresses; on loopback in tests we reach it here.
    invite.addresses = vec![setup.address.ip()];
    let invite = fastfile_core::pairing::PairingInvite::parse(&invite.to_link()).unwrap();

    let peer = setup.sender.pair(&invite).await.unwrap();
    assert_eq!(&peer.fingerprint, setup.receiver.fingerprint());
    match setup.receiver_events.recv().await.unwrap() {
        Event::Paired { peer } => assert_eq!(&peer.fingerprint, setup.sender.fingerprint()),
        other => panic!("unexpected {other:?}"),
    }
    assert!(setup.sender.home().is_trusted(setup.receiver.fingerprint()).await.unwrap());
    assert!(setup.receiver.home().is_trusted(setup.sender.fingerprint()).await.unwrap());

    // Sending afterwards needs no pairing confirmation on either side.
    let source = setup.write("note.txt", b"hello").await;
    let never_asked = |_, _| async { panic!("the pairing code should not be needed") };
    setup
        .sender
        .send(setup.request(vec![source]).await, never_asked, &CancellationToken::new(), |_| {}, |_| {})
        .await
        .unwrap();
    assert!(matches!(setup.outcome().await, Event::ReceiveCompleted { .. }));

    // The QR code works once.
    let error = setup.sender.pair(&invite).await;
    assert!(matches!(error, Err(Error::PeerCancelled { .. })), "{error:?}");
}

#[tokio::test]
async fn a_wrong_or_withdrawn_qr_code_does_not_pair() {
    let mut setup = setup(|_| Decision::Accept).await;
    let mut invite = setup.receiver.invite().await.unwrap();
    invite.addresses = vec![setup.address.ip()];

    let forged = fastfile_core::pairing::PairingInvite { token: "0".repeat(32), ..invite.clone() };
    assert!(setup.sender.pair(&forged).await.is_err());
    setup.receiver.withdraw_invite();
    assert!(setup.sender.pair(&invite).await.is_err(), "withdrawn");

    // A QR code from another device (different fingerprint) is caught by the handshake.
    let impostor = fastfile_core::pairing::PairingInvite { fingerprint: setup.sender.fingerprint().clone(), ..invite };
    assert!(matches!(setup.sender.pair(&impostor).await, Err(Error::AuthenticationFailed(_))));
    assert!(!setup.receiver.home().is_trusted(setup.sender.fingerprint()).await.unwrap());
    while let Ok(event) = setup.receiver_events.try_recv() {
        assert!(!matches!(event, Event::Paired { .. }));
    }
}

#[tokio::test]
async fn one_host_cannot_take_every_receive_slot() {
    use tokio::io::AsyncReadExt;
    let setup = setup(|_| Decision::Accept).await;
    let read = |mut stream: tokio::net::TcpStream| async move {
        let mut byte = [0u8; 1];
        tokio::time::timeout(Duration::from_millis(500), stream.read(&mut byte)).await
    };
    // Two silent connections are allowed (they would time out after the handshake limit)...
    let first = tokio::net::TcpStream::connect(setup.address).await.unwrap();
    let second = tokio::net::TcpStream::connect(setup.address).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    // ...a third one from the same host is closed at once.
    let third = tokio::net::TcpStream::connect(setup.address).await.unwrap();
    assert!(matches!(read(third).await, Ok(Ok(0) | Err(_))), "the third connection should be refused");
    assert!(read(first).await.is_err(), "the first connection stays open");
    drop(second);
}
