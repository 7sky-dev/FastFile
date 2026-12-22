# FastFile architecture

> Wire format: [PROTOCOL.md](PROTOCOL.md) · Threat model: [SECURITY.md](SECURITY.md) · Stages: [ROADMAP.md](ROADMAP.md)

## Principles

1. **One Rust core for every platform.** The protocol, cryptography, networking and file writing live
   in the `fastfile-core` crate. The same code runs in the CLI, in the desktop app (Tauri 2) and on the
   phone (Tauri 2 mobile). TypeScript is used only for the interface.
2. **Streaming everywhere.** No file is ever loaded into RAM as a whole. TCP backpressure reaches all
   the way to the sender's disk, so memory use stays flat whatever the file size.
3. **No servers.** Discovery uses UDP multicast on the LAN, and transfers go directly over TCP.
4. **The core knows nothing about the UI.** It reports state through typed events (`Event`) and
   callbacks, and the UI (CLI, React in Tauri) only displays them.

**Measured** (same Linux container, 1 GiB file, the whole process: handshake, AES-GCM, SHA-256, writing to disk):

| Implementation | Throughput | Process memory |
| --- | --- | --- |
| Rust (`fastfile-core`, current) | ~440–490 MiB/s | ~7.5 MB |
| TypeScript/Node (first version, retired) | ~200–250 MB/s | ~105 MB |

Benchmark: `cargo run --release --example loopback -- <file>`.

## Components

```mermaid
flowchart TB
  subgraph ui[Interface, TypeScript]
    REACT["apps/desktop/src<br/>React + Tailwind + zustand"]
  end

  subgraph tauri["apps/desktop/src-tauri (desktop and Android)"]
    CMDS["commands.rs<br/>(send_files, respond_incoming, untrust…)"]
    EMIT["state.rs<br/>Event → emit, decisions via oneshot"]
  end

  CLI["crates/fastfile-cli"]

  subgraph core["crates/fastfile-core"]
    SVC["service.rs<br/>FastFile: high-level API"]
    TX["transfer/<br/>sender and receiver state machines"]
    HS["handshake.rs<br/>X25519 + Ed25519 + HKDF, SAS"]
    CH["channel.rs<br/>AES-256-GCM, nonce counters, Inbox"]
    FR["frame.rs<br/>length-prefixed frames"]
    MSG["messages.rs<br/>serde + validation"]
    DISC["discovery.rs<br/>UDP multicast + PeerRegistry"]
    FILES["files.rs<br/>FileSource, FileSink, sanitization"]
    HOME["home.rs<br/>identity + trusted devices"]
  end

  REACT -- "invoke() / listen()" --> CMDS
  CMDS --> SVC
  SVC --> EMIT
  CLI --> SVC
  SVC --> TX & DISC & HOME
  TX --> CH --> FR
  TX --> FILES
  SVC --> HS --> CH
  TX --> MSG
```

### Core modules

| Module | Responsibility |
| --- | --- |
| `frame` | `u32 length ‖ body`, 1 MiB limit per frame, tells a clean close apart from a dropped connection |
| `crypto` | Ed25519 identity, fingerprint, HKDF, SAS, per-direction AES-256-GCM cipher with a nonce counter |
| `channel` | `ChannelReader` / `ChannelWriter` (connection halves, each with its own key), `Inbox`: background reading, cancel-safe, with a bounded queue (backpressure) |
| `handshake` | ephemeral key exchange, mutual authentication, fingerprint pinning |
| `messages` | `Message` enum (serde, `tag = "type"`), binary DATA, length and format validation |
| `transfer` | `send_files` / `receive_files`: OFFER/ACCEPT, DETAILS, DATA, SHA-256 on the fly, CANCEL, cleanup; read-ahead (`ReadAhead`), up to 64 unconfirmed files, parallel file commits on the receiver (`Committer`) |
| `compression` | zstd for chunks: "is it worth it" heuristics (extensions, failed attempts), compression on blocking threads, decompression with a 128 KiB limit |
| `previews` | photo thumbnails (JPEG, 256 px, EXIF orientation) sent before the receiver decides |
| `discovery` | packets, `PeerRegistry` (pure logic, testable), `LanDiscovery` (sockets on every interface) |
| `files` | streaming reads, writing to `.part` + `rename`, names that never overwrite, sanitizing names from the sender |
| `home` | `identity.json`, `trusted.json` (atomic writes, `0600` on Unix) |
| `progress` | speed from a sliding window, ETA, event throttling (max 10/s) |
| `service` | `FastFile`: ties everything together, emits `Event`, limits concurrent connections |

## Choice of stack

### Desktop and mobile: **Tauri 2 + Rust**, UI in **React + TypeScript**

| Criterion | Tauri 2 (chosen) | Electron |
| --- | --- | --- |
| Installer size | ✅ ~5–15 MB (system WebView) | ❌ ~80–100 MB (bundled Chromium) |
| Memory at rest | ✅ ~30–80 MB | ❌ ~150–300 MB |
| Transfer performance | ✅ native Rust, AES-NI, no GC | ⚠️ good (OpenSSL), but GC and buffer copies |
| Phone | ✅ the same core through Tauri 2 mobile | ❌ none; needs a separate stack (React Native) |
| Security | ✅ permission model (capabilities), no Node in the renderer | ⚠️ needs careful configuration (contextIsolation, sandbox) |
| Consistent look | ⚠️ different WebViews (WebView2, WKWebView, WebKitGTK) | ✅ the same Chromium everywhere |

**Rationale:** the goal is a fast, light app with one core for desktop and phone. Rust gives
predictable performance without a garbage collector, and Tauri 2 lets the same `fastfile-core` crate
run on Windows, Linux and Android (macOS and iOS would build too, but are untested). The interface
stays in React + TypeScript, so working on the look is as convenient as in Electron. WebView
differences are kept small by sticking to standard CSS (Tailwind) and testing on three systems in CI.

UI stack: **Vite + React 19 + TypeScript (strict)**, **Tailwind CSS v4**, **Zustand**, **Motion**
(state animations), **lucide** (icons). The types of all data coming from Rust are generated by
`ts-rs`, so the frontend and the backend cannot drift apart.

### Mobile notes

- The same `src-tauri` crate builds for desktop and Android. Everything that differs lives in
  `platform.rs` (`#[cfg(desktop)]` / `#[cfg(mobile)]`): where the identity is kept (keychain vs the
  app's private folder), the default download folder (`Download/FastFile` on Android), the device type
  and opening files. The tray, single-instance and keychain exist only in the desktop build.
- The Android picker returns `content://` URIs, not paths. The `fs` plugin opens them through the
  system and the core receives a ready handle (`FileSource::from_open_file`), so the sender does not
  care where a file comes from.
- Android needs a `WifiManager.MulticastLock` to receive multicast: `MainActivity.kt` holds it for the
  whole life of the app (permissions in `AndroidManifest.xml`).
- iOS would need the *Local Network* permission and the `com.apple.developer.networking.multicast`
  entitlement.
- That is why mobile also has **QR** pairing (`core::pairing`: addresses + port + fingerprint +
  one-time token), which works without multicast. The scanner is `tauri-plugin-barcode-scanner`.
- **Background receiving:** `ReceiveService.kt` is a foreground service (`connectedDevice`) with a
  "ready to receive" notification. It holds the Wi-Fi and multicast locks, so Android does not put the
  network to sleep when the app leaves the screen; the Rust engine keeps running in the same process.
  Swiping the app away from recents stops the service.
- **Share → FastFile:** `SharePlugin.kt` (a small Tauri plugin inside the Android project) collects the
  URIs from `SEND`/`SEND_MULTIPLE` intents, and `share.rs` hands them to the UI through the
  `shared_files` command at startup and every time the app comes back on screen. The files land in the
  selection, ready to send.
- The phone's name is its marketing name from `getprop` (e.g. "Redmi Note 13 Pro"), because phones
  have no host name.
- The UI recognizes a phone by `identity.platform` (`useIsMobile`): a single column, a scan button
  instead of a QR code, and no folders, "show in folder" or theme switch (the phone follows the system).

## Sending flow

```mermaid
sequenceDiagram
  autonumber
  participant A as Sender (FastFile)
  participant N as LAN
  participant B as Receiver (FastFile)

  B->>N: UDP multicast ANNOUNCE {fingerprint, alias, port} (every 3 s)
  A->>N: UDP multicast QUERY
  B-->>A: ANNOUNCE (immediately, as an answer)
  A->>B: TCP connect(address, port)
  Note over A,B: Handshake (PROTOCOL.md §3) → AES-256-GCM channel, SAS code
  A->>B: OFFER {files, sizes, details, compression: [zstd]}
  par unknown device
    A->>A: show SAS "482 913", the user confirms
  and
    B->>B: show the request (+ the same SAS if unknown)
  end
  A->>B: DETAILS {text, previews} (trusted: at once, new device: after the code is confirmed)
  B-->>A: ACCEPT {compression: zstd} / REJECT
  Note over A: data only after ACCEPT and SAS confirmation
  loop for every file (without waiting for FILE_RESULT, max 64 in flight)
    A->>B: DATA / DATA_ZSTD × n (128 KiB, SHA-256 computed on the fly)
    A->>B: FILE_END {sha256}
    B->>B: compare the hash, rename .part → final name
    B-->>A: FILE_RESULT {ok} (in order, once the file is on disk)
  end
  Note over A,B: either side may send CANCEL at any moment
```

## UI states

```mermaid
stateDiagram-v2
  [*] --> Searching
  Searching --> Connecting: device picked
  Connecting --> Pairing: new device (SAS)
  Connecting --> AwaitingAcceptance: trusted
  Pairing --> AwaitingAcceptance: codes match
  Pairing --> Failed: codes differ
  AwaitingAcceptance --> Transferring: ACCEPT
  AwaitingAcceptance --> Rejected: REJECT
  Transferring --> Done: every FILE_RESULT ok
  Transferring --> Cancelled: CANCEL
  Transferring --> Failed: hash / network
  Done --> [*]
```

`SendState` (`connecting`, `handshake`, `awaiting-decision`, `transferring`, `completed`) and
`Event` (`PeerFound`, `ReceiveProgress`, `ReceiveCompleted`, `ReceiveFailed`…) are core types with
`serde::Serialize`, so in Tauri they reach the frontend without any manual mapping.

## Desktop app (`apps/desktop`)

The Tauri backend is a thin adapter: it holds no transfer logic and only translates the core into
commands and events.

- **User decisions through `oneshot`.** The core calls `on_incoming` and waits for a `Decision`. The
  adapter emits `incoming-request`, parks the `oneshot::Sender` in a map under `transferId` and waits
  (max 110 s, less than the sender's 120 s). The `respond_incoming` command from the UI takes it out of
  the map and answers. A `Drop` guard cleans up the entry in every case (answer, timeout, cancellation
  by the sender). The sender's "do the codes match?" question works the same way
  (`pairing-request` → `confirm_pairing`).
- **Events:** `peer-found/updated/lost`, `incoming-request`, `incoming-details`,
  `receive-progress/completed/failed`, `pairing-request`, `send-state`, `send-progress`,
  `history-added`, `update-progress`. Payloads are core types with `serde`.
- **Errors with a category.** `send` (files and/or text) returns `{ kind, message }`, so the UI shows
  "rejected" differently from "the security check failed".
- **Least privilege.** The window capability is `core:default`, `dialog:allow-open` and reading/writing
  text in the clipboard. Revealing a file in the file manager goes through a custom `reveal` command
  that accepts only paths inside the download folder, and a link from received text is opened by
  `open_link`, which accepts only `http(s)://` addresses. CSP: `default-src 'self'`, no inline scripts.
- **Settings** (`settings.rs`, `desktop-settings.json` next to the identity): the name and folder are
  changed in the running engine (`FastFile::update`), and the new name is announced on the network at
  once. Auto-accept applies only to devices already paired with a code.
  The language (system, English or Polish) also covers the tray menu and the notifications.
- **Key in the system store** (`core::keychain`, feature `keychain`): the core defines a `SecretVault`
  trait and an implementation on `keyring`. The app and the CLI use it for the default `~/.fastfile`,
  so they are the same device with the same trusted list. An existing key file is migrated, and when
  there is no store (e.g. Linux without Secret Service) the file stays. Settings show where the key is.
- **Tray and notifications** (`tray.rs`): closing the window hides it and the device keeps receiving.
  An incoming transfer brings the window to the front, and when it is in the background, shows a
  notification. `single-instance` makes a second launch just show the window.
- **History** (`history.rs`, `history.json`): the `Recorder` in `state.rs` remembers the start of every
  transfer (who, what, text) and adds an entry when it ends, in both directions. Folders are stored as
  one item, the list holds at most 500 entries, and writes are atomic.
- **Updates** (`updater.rs`, desktop only): `check_update` / `install_update` on
  `tauri-plugin-updater`. Without a public key in `tauri.conf.json` the commands return
  `not-configured`, and the UI explains that updates work only in released builds.
- **Pasting images** (`clipboard.rs`, desktop only): `paste_image` saves an image from the clipboard as
  a PNG in the app cache (removed after 24 h) and adds it to the selection.
- **Several transfers at once.** The engine accepts up to 4 receives at the same time
  (`MAX_CONCURRENT_RECEIVES`); events carry `transferId`, and the UI queues the questions and shows
  them one by one.
- **Types from Rust.** `cargo test -p fastfile-desktop export_bindings` writes `src/lib/bindings/*.ts`
  (ts-rs, respecting serde attributes). The mock uses these types too, so any drift is a compile error.

Frontend (React 19 + strict TypeScript + Tailwind v4 + zustand + Motion):

```
src/lib/bindings/  types generated from Rust (do not edit by hand)
src/lib/backend/   Backend interface + implementations: tauri.ts (invoke/listen) and mock.ts (simulation)
src/store/         zustand: peers, selection (files + text), transfers, history, updates, ui;
                   actions.ts = intents + event wiring
src/components/    views; they never talk to the backend directly, only through actions.ts
src/lib/i18n.ts    PL/EN with typed keys
src/dev/scenes.ts  browser only: `?scene=transfers&theme=dark` sets up the UI for screenshots
```

Thanks to `mock.ts` the UI runs in a plain browser (`pnpm dev`) with simulated devices and transfers,
which speeds up work on the look and gives repeatable screenshots. Dropping files on a device card
(Tauri `onDragDropEvent` + `elementFromPoint`) sends them at once; dropping them anywhere else adds
them to the selection.

## Design decisions (short ADRs)

| Decision | Why |
| --- | --- |
| Rust + Tauri 2 instead of Electron | Performance, memory, size, one core for desktop and mobile (see above). |
| Own handshake instead of TLS | Works the same on every platform, phones included, with no certificate generation and no dependence on system trust stores. Modelled on SIGMA-I / Noise XX and built from audited primitives (dalek, RustCrypto). Details: SECURITY.md. |
| SAS (6 digits) instead of a typed PIN | Comparing a code on two screens protects against MITM just as well and needs no typing. QR for mobile. |
| Channel halves + background `Inbox` | The sender streams data and still sees a CANCEL from the receiver; background reading is cancel-safe in `select!`, and the bounded queue keeps backpressure. |
| JSON for control, binary DATA | Control messages are rare (readable, easy to evolve); DATA has a 5-byte header and is encrypted in place, with no extra copies. |
| Hash computed on the fly, sent at the end | Each file is read exactly once. |
| Write to `.part` + `rename` | A file appears only after its SHA-256 is verified; cancelling leaves no garbage (also when a task is aborted, thanks to `Drop`). |
| Language-independent protocol | The first version was written in TypeScript. Before removing it, Rust ↔ TS compatibility was checked both ways (same SAS code, same hashes), which shows the spec in PROTOCOL.md is complete. |
