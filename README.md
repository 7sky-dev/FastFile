# FastFile

**Secure, fast file transfer between devices on your local network. No cloud, no accounts, no servers.**

<p align="center">
  <img src="docs/screenshots/transfers-light.png" alt="FastFile: nearby devices, files ready to send and transfers in progress" width="820">
</p>

FastFile finds nearby devices automatically and sends files directly over your LAN, end-to-end
encrypted, with every file verified by SHA-256. The engine is written in Rust and shared by the
command line, the desktop app and the Android app.

## Highlights

- ⚡ **Fast and frugal.** 1 GiB end to end (handshake, AES-256-GCM, SHA-256, disk write) at
  400–490 MiB/s on loopback with **~13 MB** of memory for both ends, whatever the file size. Thousands
  of small files stream without a round trip each (5000 photos-sized files: 5.5 s → 1.6 s).
- 🗜️ **Compression only where it pays.** Negotiated zstd, on several cores, skipped for photos,
  videos and archives: a text log over 1 Gbit/s goes **3× faster** (113 → 327 MiB/s).
- 🔒 **End-to-end encrypted with forward secrecy.** X25519 key exchange, Ed25519 device identities,
  AES-256-GCM, SIGMA-I-style mutual authentication. See the [security model](docs/SECURITY.md).
- 🤝 **Pairing without passwords.** First contact shows a 6-digit code on both screens; confirmed
  devices are remembered and pinned by fingerprint.
- 📡 **Zero-config discovery** over UDP multicast on every network interface.
- 🦀 **One Rust core for every platform** (CLI, Tauri desktop, Tauri mobile). `unsafe` is forbidden,
  secrets are zeroized, all cryptography comes from audited RustCrypto / dalek crates.
- 🖥️ **Native desktop app** (Tauri 2 + React): drag & drop files or whole folders onto a device,
  live speed and ETA, several transfers at once with queued requests, tray icon and notifications,
  light and dark themes, English and Polish.
- 📋 **Texts and the clipboard too.** Send a note, a link or whatever is in the clipboard (Ctrl+V),
  alone or with files; links open with one click on the other side. A screenshot in the clipboard
  becomes a PNG to send.
- 🖼️ **See the photos before accepting.** The request shows thumbnails of the offered photos. A new
  device gets them (and any text) only after the sender has confirmed the pairing code.
- 👥 **Several devices at once**, a **transfer history** on each device, and **signed automatic
  updates** on desktops.
- ⏯️ **Interrupted transfers resume.** If the connection drops or an app closes, sending the same
  file again continues where it stopped, and the whole file is still SHA-256 verified.
- 🔑 **Private key in the OS keychain** (Windows Credential Manager, macOS Keychain, Secret Service),
  migrated automatically, with a file fallback where no keychain exists.
- 🧬 **Types generated from Rust.** The UI's TypeScript types come from the Rust structs via `ts-rs`,
  so the front end and back end cannot drift apart (it already caught two mismatches).
- 🧪 **78 Rust tests + 23 UI tests + 5 fuzz targets**, including tampered ciphertext, wrong fingerprints, low-order
  keys, path traversal, concurrent transfers, keychain migration, resuming after a lost connection,
  cancellation and real multicast discovery.

> The first prototype was written in TypeScript. The Rust rewrite is about **2× faster with 14× less
> memory**, and stays wire-compatible: both versions exchanged files in both directions before the
> TypeScript one was retired.

## Screenshots

| Incoming transfer from a new device | Pairing code on the sender |
| --- | --- |
| ![Incoming request with the pairing code](docs/screenshots/incoming-dark.png) | ![Pairing confirmation](docs/screenshots/pairing-light.png) |
| **Dark theme** | **Drop files straight onto a device** |
| ![Transfers in dark mode](docs/screenshots/transfers-dark.png) | ![Dragging files over a device](docs/screenshots/drop-dark.png) |
| **Settings and trusted devices** | **Two devices sending at once** |
| ![Settings](docs/screenshots/settings-light.png) | ![A queued second request](docs/screenshots/queue-dark.png) |
| **Resuming an interrupted transfer** | **Pairing a phone by QR code** |
| ![Resumable incoming transfer](docs/screenshots/resume-dark.png) | ![QR code for pairing a phone](docs/screenshots/qr-dark.png) |
| **Sending a text or the clipboard** | **One send, several devices** |
| ![Text composer](docs/screenshots/text-light.png) | ![Picking several devices](docs/screenshots/multi-dark.png) |
| **Transfer history** | **A link received from a phone** |
| ![Transfer history](docs/screenshots/history-light.png) | ![Incoming text](docs/screenshots/text-incoming-dark.png) |

<p align="center">
  <img src="docs/screenshots/phone-dark.png" alt="FastFile on an Android phone" width="260">
  <img src="docs/screenshots/phone-paired-pl.png" alt="Phone paired with a computer" width="260">
</p>

## Desktop app

Requires Rust, Node 20+ and pnpm, plus the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS (on Linux:
`libwebkit2gtk-4.1-dev librsvg2-dev libayatana-appindicator3-dev`).

```bash
cd apps/desktop
pnpm install
pnpm tauri dev      # the app, with hot reload
pnpm tauri build    # installers in target/release/bundle
pnpm dev            # UI only, in a browser, with a simulated network (no Rust needed)
```

The browser mode uses a mock backend; `?scene=transfers|incoming|queue|text|compose|multi|history|update|pairing|qr|qr-paired|drag|settings|empty`,
`&theme=dark`, `&lang=pl` and `&platform=android` (phone layout) freeze a given state, which is how
the screenshots above were made.

### Android

Install Android Studio (SDK, NDK, command-line tools), set `JAVA_HOME`, `ANDROID_HOME` and
`NDK_HOME`, and add the Rust targets
(`rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android`).
The Android project is already generated in `src-tauri/gen/android`.

```bash
pnpm tauri android dev      # phone with USB debugging, or an emulator
pnpm tauri android build    # APK / AAB
```

To pair, open **Pair a phone** (QR icon) on the computer and tap the scan icon on the phone.

### Releases and updates

Pushing a version tag (`git tag v0.1.0 && git push origin v0.1.0`) runs
[`.github/workflows/release.yml`](.github/workflows/release.yml). It builds the Windows installer, the
Linux AppImage and `.deb`, and a signed Android APK, and attaches them to a **draft** release together
with `latest.json`. Publishing the draft makes it the latest release.

Desktop builds update themselves from that `latest.json` with
[`tauri-plugin-updater`](https://v2.tauri.app/plugin/updater/). Every update is signed with a minisign
key whose public half is in `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`, and the app
refuses anything that does not verify. Builds without a public key say so in the settings and never
check.

The release workflow needs these repository secrets:

| Secret | What it is |
| --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | the updater key from `pnpm tauri signer generate` |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password |
| `ANDROID_KEY_BASE64` | the Android keystore (`.jks`), base64-encoded |
| `ANDROID_KEY_ALIAS` | the key alias in the keystore |
| `ANDROID_KEY_PASSWORD` | the keystore and key password |

For a local signed APK, put the same three values in `src-tauri/gen/android/keystore.properties`
(`keyAlias`, `password`, `storeFile`); the file is gitignored.

## Command line

Requires a recent stable Rust (`rustup`).

```bash
cargo build --release

# Device A
./target/release/fastfile receive

# Device B (same network)
./target/release/fastfile send ./holiday-video.mp4
```

Try it on one machine with two identities:

```bash
cargo run --release --bin fastfile -- receive --home .fastfile-dev/a --alias Desktop --dir .fastfile-dev/inbox
cargo run --release --bin fastfile -- send README.md --home .fastfile-dev/b --to Desktop
```

| Command | What it does |
| --- | --- |
| `fastfile receive [--dir] [--auto-accept] [--qr]` | Announce this device and wait for transfers; `--qr` also prints a pairing QR code |
| `fastfile pair <fastfile://pair?…>` | Pair with a device whose QR code you scanned |
| `fastfile send [file or folder...] [--text <text \| ->] [--to <name \| fingerprint \| host:port>]` | Send files, folders and/or a text (`-` reads it from stdin) |
| `fastfile devices` | List devices on the network |
| `fastfile trust [list \| remove <fp>]` | Manage paired devices |
| `fastfile whoami` | Show this device's fingerprint |

## Architecture

```mermaid
flowchart LR
  UI[apps/desktop/src<br/>React + TypeScript UI] -- invoke / events --> TAURI[apps/desktop/src-tauri<br/>Tauri 2: desktop + mobile]
  CLI[crates/fastfile-cli] --> CORE
  TAURI --> CORE[crates/fastfile-core<br/>discovery · handshake · encrypted channel · transfer · trust store]
```

```
crates/
  fastfile-core/   The engine: protocol, crypto, networking, file I/O. Tests in tests/, benchmark in examples/
  fastfile-cli/    The `fastfile` command (stage 1 demo)
apps/
  desktop/         React UI (src/) + Tauri 2 shell (src-tauri/); Android/iOS from the same code (stage 3)
fuzz/              cargo-fuzz targets for everything that parses bytes from the network or a QR code
docs/              Architecture, protocol spec, security model, roadmap
```

Read more: [Architecture](docs/ARCHITECTURE.md) · [Protocol spec](docs/PROTOCOL.md) ·
[Security model](docs/SECURITY.md) · [Roadmap](docs/ROADMAP.md)

## Security at a glance

| Threat | Defence |
| --- | --- |
| Eavesdropping on the LAN | AES-256-GCM with per-connection ephemeral keys (forward secrecy) |
| Man-in-the-middle | Ed25519 signatures over the handshake transcript, short authentication string on pairing, fingerprint pinning |
| Tampered, replayed or reordered data | GCM tags with implicit per-direction nonce counters |
| Malicious sender | File name sanitisation (no `../`, no reserved names), size checks, message validation, frame size limit |
| Corrupted files | Streaming SHA-256; files only appear after verification |

## Development

```bash
cargo test --workspace                       # unit, crypto and end-to-end tests
cargo clippy --workspace --all-targets       # pedantic lints
cargo fmt --all
cargo run --release --example loopback -- <path> [rtt ms] [Mbit/s]   # throughput benchmark
cargo +nightly fuzz run message              # fuzzing (targets in fuzz/: message, frames, discovery, pairing_link, handshake)
cargo doc --open                             # API documentation
cargo test -p fastfile-desktop export_bindings   # regenerate the UI's TypeScript types
cd apps/desktop && pnpm typecheck && pnpm test   # UI type check and unit tests
```

## Roadmap

- [x] **Stage 1:** Rust core, discovery, encrypted transfer, CLI
- [x] **Stage 2:** Tauri 2 desktop app (drag & drop, folders, themes, settings, tray, notifications,
      OS keychain, parallel receives)
- [ ] Installers in GitHub Releases, UI end-to-end tests
- [x] **Stage 3:** Android build, phone layout, QR pairing, "Share to FastFile", background receiving
      (iOS would build from the same code but needs a Mac, so it is not planned for now)
- [x] **Stage 4:** resumable transfers, read-ahead and pipelining, zstd compression, fuzzing
      (several TCP connections per transfer postponed: one connection is no longer the bottleneck)

## License

FastFile is licensed under the [Apache License 2.0](LICENSE).
