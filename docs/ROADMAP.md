# Roadmap

Every stage ends with a working, tested version that can be shown.

## Stage 1: Rust core + CLI ✅

- [x] Cargo workspace: `fastfile-core` (library) and `fastfile-cli` (the `fastfile` binary)
- [x] Lints: `unsafe_code = "forbid"`, `clippy::pedantic`; `rustfmt`; CI on Windows/macOS/Linux
- [x] Frames, AES-256-GCM channel, X25519/Ed25519 handshake with SAS, fingerprint pinning
- [x] Transfer: OFFER/ACCEPT/REJECT, DATA, SHA-256 on the fly, CANCEL from both sides, writing to `.part` + `rename`
- [x] Discovery over UDP multicast on every interface + `PeerRegistry`
- [x] Identity and the list of trusted devices
- [x] CLI: `receive`, `send`, `devices`, `trust`, `whoami`
- [x] 31 tests (unit, cryptographic, end-to-end over TCP, multicast) + the `examples/loopback.rs` benchmark
- [x] Compatibility with the first TypeScript version confirmed both ways, then the TS version was retired

## Stage 2: desktop app (Tauri 2) ✅

- [x] `apps/desktop`: Vite + React 19 + strict TypeScript, `src-tauri` depending on `fastfile-core`
- [x] Tauri commands (`identity`, `peers`, `send`, `cancel_send`, `confirm_pairing`, `respond_incoming`,
      `cancel_receive`, `trusted_devices`, `untrust`, `reveal`, `open_downloads`); core `Event`s through `app.emit()`
- [x] User decisions (acceptance, matching codes) through a `oneshot` resolved by a command from the UI
- [x] Screens: search radar, device list, drag & drop of files and folders (also straight onto a device),
      pairing with an SAS code, incoming transfer dialog with a countdown, progress with speed and ETA,
      success / rejection / error, trusted devices
- [x] Light/dark/system theme, Tailwind v4, animations (Motion), PL/EN
- [x] **Folders:** relative paths in `name`, every segment sanitized, structure recreated
- [x] Error categories in the core (`Error::kind()`), least-privilege window permissions, CSP without inline code
- [x] Backend mock for working in the browser and for screenshots; the real app tested against the CLI both ways
- [x] System notifications while the window is in the background; tray icon; closing the window = running
      in the background; a single app instance (a second launch shows the window)
- [x] Settings: device name (announced on the network at once), download folder, auto-accept for trusted
      devices, notifications, tray
- [x] Identity key in the system key store (`keyring`), automatic migration from the file, the file as a
      fallback; checked against a real Secret Service
- [x] Up to 4 receives at once, queued questions ("waiting: 1"), cancelling per transfer; a race when
      writing `trusted.json` concurrently fixed along the way
- [x] TS types generated from Rust (`ts-rs`, `cargo test -p fastfile-desktop export_bindings`);
      they immediately caught two mismatches (`transfer_id` in `ReceiveResult::Rejected`, the mock)

Postponed:

- [ ] Installers through `tauri-action` in GitHub Releases, signing
- [ ] UI end-to-end tests (WebdriverIO + `tauri-driver`)

## Stage 3: phone (Tauri 2 mobile)

- [x] The same `src-tauri` built for Android (`gen/android`); `platform.rs` gathers the desktop/mobile
      differences; responsive UI (one React codebase, single-column layout below `md`)
- [x] Android: `MulticastLock` in `MainActivity.kt`; sending from content URIs through the `fs` plugin
      (`FileSource::from_open_file`), receiving into `Download/FastFile`
- [ ] iOS: Local Network permission, multicast entitlement, saving to the app folder + "Share"
      (not planned for now: it needs a Mac)
- [x] **QR** pairing: the desktop (and `fastfile receive --qr`) shows `fastfile://pair?…` with a one-time
      token, the phone scans it (`tauri-plugin-barcode-scanner`, pinning without SAS);
      `fastfile pair <link>` in the CLI
- [x] Sharing from the system ("Share to FastFile"): `SharePlugin.kt` + `shared_files`
- [x] Background receiving: a foreground service with a notification (`ReceiveService.kt`)
- [x] The phone's model name as the default device name; the CLI and the app share the key in the keychain
- [ ] Tests on real devices: phone ↔ Windows ✅, phone ↔ Linux, macOS (needs a Mac)

## Stage 4: performance and reliability

- [x] **Pipelining:** reading and hashing from disk ahead of time on a separate task; up to 64 files
      without waiting for `FILE_RESULT`; the receiver commits up to 8 files in parallel, without `fsync`
      per file (5000 files of 2 KiB: 5.5 s → 1.6 s; 1 GiB: ~370 → 400–490 MiB/s on loopback)
- [ ] Several TCP connections per transfer: postponed, because one connection is no longer the bottleneck
      (encryption and the disk are), and every connection is a separate handshake
- [x] **Resuming:** the receiver keeps the `.part`, `ACCEPT` carries `resume: [{ fileIndex, offset }]`, and the
      sender continues from the offset. Instead of a tree hash, both sides re-hash the locally stored beginning
      with SHA-256 (reading from disk is many times faster than the network), so the protocol and whole-file
      verification stayed unchanged (details in PROTOCOL.md §5)
- [ ] ~~BLAKE3 with chunk verification~~: measured and dropped (SHA-256 is not the bottleneck)
- [x] zstd compression negotiated in OFFER/ACCEPT, in parallel on several cores, only for data that
      compresses (a text log over 1 Gbit/s: 113 → 327 MiB/s; photos and videos unchanged)
- [x] Fuzzing (`cargo fuzz`): messages (with DATA_ZSTD), frames, discovery, QR links, handshake
- [ ] Benchmark in CI with a chart in the README

## Stage 5: features and portfolio polish

- [x] **Text and clipboard:** text up to 100,000 bytes (alone or together with files, in DETAILS);
      in the app a "Text" dialog with pasting from the clipboard, Ctrl+V outside text fields, copying and
      opening links after receiving; in the CLI `fastfile send --text "…"` (`-` reads stdin)
- [x] **Transfer history** (`history.rs`, `history.json`, max 500 entries): both directions, result,
      text, "show in folder"; it can be turned off and cleared
- [x] **Sending to several devices at once:** "Several" mode in the device list, a separate transfer to
      each; pairing code questions queued
- [x] **Automatic updates** (desktop, `tauri-plugin-updater`): a check at startup, a banner, download with
      progress and restart; only signed updates. Still missing: the signing key and published releases
      (see README, "Releases and updates")
- [x] **Photo previews before accepting:** the DETAILS message (0x1A) with JPEG thumbnails (up to 12,
      256 px, EXIF, the `image` crate); a new device gets text and thumbnails only after the sender
      confirms the code
- [x] **Image from the clipboard:** Ctrl+V with an image (e.g. a screenshot) saves a PNG in the app cache
      ("Clipboard 2026-12-20 14.03.05.png") and adds it to the selection (desktop)
- [ ] Project website (self-hosted) with a demo GIF and `cargo doc`, signed releases
- [x] Security review following SECURITY.md (2026-12-20: 8 findings, all fixed; table in SECURITY.md)
