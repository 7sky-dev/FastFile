# FastFile security

## What is protected

File contents and names, device identities from strangers on the same network (e.g. public Wi-Fi),
data integrity, and the receiver's file system from a malicious sender.

## Threat model

| Attacker | Can | Defense |
| --- | --- | --- |
| Passive LAN eavesdropper | read traffic | AES-256-GCM, keys from ephemeral X25519 (forward secrecy). AUTH is encrypted. |
| Active MITM (ARP spoofing, forged ANNOUNCE) | intercept and relay traffic | Ed25519 signatures over the transcript + SAS comparison when pairing + a pinned fingerprint for trusted devices and for devices from discovery |
| Frame tampering / replay | modify, inject, replay | GCM tag, nonce from an implicit counter, frame length in the AAD |
| Malicious sender | `../../.bashrc`, `CON`, 50 GB instead of 5 KB, garbage JSON | `sanitize_file_name`, writes only into the target folder, size checks, message validation after parsing, 1 MiB frame limit |
| Discovery spam | flood UDP, inject thousands of fake devices | packets >2 KiB and invalid ones ignored, device TTL, at most 64 devices in the list, at most one QUERY answer per second |
| Hogging connections | open connections and stay silent | at most 4 connections at once and 2 per IP address; 10 s for the handshake and for OFFER, 150 s of silence drops the connection |
| Name spoofing | "invoice‮fdp.exe" displayed as "invoiceexe.pdf", a nice thumbnail next to an `.exe` | control and bidi characters in file and device names are rejected (OFFER, AUTH, discovery), thumbnails only for files with a photo extension |
| Unsolicited transfers | send files | every transfer needs acceptance (auto-accept only for trusted devices and only when enabled) |

**Out of scope for the MVP:** malware on the user's device, network-level DoS (flooding the link,
many IP addresses at once), traffic analysis (sizes and timing are visible).

## Primitives

| Purpose | Algorithm (crate) | Notes |
| --- | --- | --- |
| Key exchange | X25519 (`x25519-dalek`) | ephemeral per connection, non-contributory results (low-order points) rejected |
| Identity | Ed25519 (`ed25519-dalek`, `verify_strict`) | generated on first launch, fingerprint = SHA-256(public key) |
| KDF | HKDF-SHA256 (`hkdf`, `sha2`) | salt = transcript hash, separate `info` for the keys and the SAS |
| Encryption | AES-256-GCM (`aes-gcm`) | one key per direction, max 2⁶⁴ frames, AES-NI/CLMUL detected at runtime |
| File integrity | SHA-256 (`sha2`) | computed while streaming, compared in constant time |

All primitives come from the RustCrypto and dalek crates. The core implements none of them itself, and
`unsafe` is forbidden across the whole workspace (`unsafe_code = "forbid"`). Secrets (the identity key,
session keys, the ephemeral secret) are zeroed on drop (`zeroize`), and `Debug` for an identity never
prints the key.

## Why a custom handshake and not TLS

This is a deliberate decision, described in ARCHITECTURE.md. The construction is not new: it is SIGMA-I
(Krawczyk, the basis of IKE) in a layout close to Noise XX. Every step has a test, including a flipped
bit in the ciphertext, a wrong fingerprint and a low-order key (`crates/fastfile-core/tests/handshake.rs`).
Before production use, a ready-made Noise implementation or an audit is worth considering.

## Pairing and trust

1. First connection to a new device: both sides show a 6-digit SAS. The users confirm that the codes
   are the same (as with Bluetooth pairing).
2. After confirmation the fingerprint goes into `trusted.json`. Later connections need no code, and
   the device gets a padlock icon.
3. When a device is picked from the discovery list, the fingerprint from ANNOUNCE is pinned. If
   someone else answers at that address, the handshake ends with `AUTHENTICATION_FAILED`.
4. Instead of the SAS, a **QR code** can be scanned (phone ↔ computer). The code holds the computer's
   fingerprint and a one-time 128-bit token valid for 10 minutes. The phone pins the fingerprint from
   the code, so a MITM would have to forge an Ed25519 key; the computer trusts only whoever knows the
   token, i.e. whoever saw the screen. The invitation disappears after the first use, when the window
   closes, or when it expires. Details: PROTOCOL.md §5.
5. Trust can be revoked: `fastfile trust remove <fingerprint>`.

Until the sender confirms the code, a new device receives only file names and sizes. Text and photo
thumbnails (DETAILS) are sent only after confirmation, so a MITM that relays traffic until the codes
are compared never sees them.

The chance that a MITM hits the same SAS: 1 in 10⁶ per attempt, and every attempt needs user
interaction.

## Desktop app

- The window has only the `core:default` and `dialog:allow-open` permissions (`capabilities/default.json`).
  JavaScript has no file system access: paths go to Rust, which reads the files itself.
- "Show in folder" is a custom `reveal` command that refuses paths outside the download folder (and
  paths with `..`), so even a compromised frontend cannot open an arbitrary location.
- CSP `default-src 'self'`, no inline scripts and no external resources (no CDNs, no web fonts).
- The incoming transfer dialog shows the SAS for new devices. Focus starts on "Decline", so a stray
  Enter never accepts files; no answer within 110 s means a refusal.
- Thumbnails from DETAILS are checked in Rust (base64, JPEG header, ≤ 48 KiB) and reach the window only
  as `<img src="data:image/jpeg;base64,…">` (the CSP allows `img-src data:`), never as HTML. Decoding is
  done by the WebView's image engine, as with any image from the web.
- On Windows, received files get the "downloaded from another computer" mark (`Zone.Identifier`, as
  browsers do), so SmartScreen and Office warn before running or opening them.
- The CSP also forbids `<object>`, `<base>`, forms and frames.
- Android: "Share → FastFile" accepts only `content://` URIs from other apps. `file://` and FastFile's
  own FileProvider are ignored, so another app cannot get FastFile's private files (e.g. the identity
  key) sent out.

## Review of 2026-12-20

Reviewed: the handshake and cryptography, frames and messages, transfers, file writing, resuming,
discovery, QR pairing, app commands, permissions and CSP, the Android manifest and sharing. The
cryptography (SIGMA-I, per-direction keys, nonce counter, `verify_strict`, rejecting low-order points,
encrypted AUTH) needed no changes. Found and fixed:

| # | Severity | Problem | Fix |
| --- | --- | --- | --- |
| 1 | medium | `IDLE_TIMEOUT` was defined but unused: any device (without pairing) could stay silent forever after the handshake and take all 4 receive slots | 10 s for the first message after the handshake, 150 s of silence drops any connection |
| 2 | medium | one computer could take every slot by reconnecting every 10 s | at most 2 connections per IP address |
| 3 | medium | bidi characters (U+202E) in a file name changed how the name looked in the accept dialog; a sender could also attach a photo thumbnail to an `.exe` | control and bidi characters in names are a protocol violation (our sender replaces them with `_`), and writing replaces them too; thumbnails only for files with a photo extension |
| 4 | medium | Android: a "share" intent with `file://` could make FastFile read its own private files | only `content://` from other apps |
| 5 | low | Windows: received files had no mark of origin, so no SmartScreen warning | `Zone.Identifier` with `ZoneId=3` |
| 6 | low | discovery: an unbounded device list and an answer to every QUERY (traffic reflection) | 64-device limit, at most one answer per second |
| 7 | low | Unix: the key file briefly existed with default permissions before `chmod 0600` | created with `0600` from the start |
| 8 | informational | CSP without `object-src`, `base-uri`, `form-action`, `frame-src` | added as `'none'` |

Deliberately left as is (described below): unsigned discovery (a GOODBYE with someone else's
fingerprint hides that device from the list but does not let anyone impersonate it), permanent trust
after the first acceptance, any device name for a new sender ("trusted" status comes from the
fingerprint, not the name), received texts stored in plain text in the history (history can be turned
off), and TCP listening on all interfaces.

## Known limitations (honestly)

- In the desktop app the identity's private key is in the system key store (Credential Manager /
  Keychain / Secret Service), and `identity.json` holds only the public key. When there is no store,
  the key stays in a file with `0600` permissions. The CLI with the default `~/.fastfile` uses the same
  store (with its own `--home` it keeps the key in a file). On the phone the key lives in the app's
  private folder, which other apps cannot access. The app's settings say plainly which case applies.
- Auto-accept (off by default) applies only to paired devices; someone who steals a trusted device's
  key could then send files without asking (they can never overwrite anything).
- Resuming trusts that the `.part` file in the download folder was not swapped between attempts. A
  swap cannot go unnoticed, though: the SHA-256 in FILE_END covers the whole file, so such a file is
  rejected and deleted. The resume key includes the sender's fingerprint, so another device cannot
  finish someone else's file.
- The SAS length (20 bits) is a UX trade-off, standard for numeric comparison.
- Discovery is not authenticated (like mDNS or LocalSend). A fake ANNOUNCE with someone else's
  fingerprint ends in a handshake error (the fingerprint is pinned), and a fake GOODBYE hides the
  device from the list until its next announcement (3 s).
- Accepting a transfer from a new device (after comparing the code) adds it to the trusted list
  permanently. It can be removed in the settings or with `fastfile trust remove`.
- A new device can call itself anything, e.g. the same as your laptop. The accept dialog then shows the
  code and a "New device" warning; the "trusted" padlock depends only on the key fingerprint.
- The transfer history stores received texts (e.g. a pasted password) in plain text in `history.json`
  in the app folder. It can be turned off and cleared in the settings.
- The receiver listens for TCP on all interfaces (VPN included). Nothing is accepted without a code or
  trust, but the port is visible.
- File names and sizes are inside OFFER, so only the other side sees them, but their number and total
  size are visible to an eavesdropper through the amount of traffic.
- Compression (zstd before AES-GCM) tells an eavesdropper how well the data compresses (frame sizes).
  CRIME/BREACH-style attacks, however, need a secret mixed with attacker data in one compression
  context; here every file chunk is compressed separately and contains only file contents, so all that
  leaks is "text or photo".
- The receiver does not `fsync` after every file (just like browsers when downloading): with thousands
  of small files that took most of the time. A power cut right after a transfer may therefore lose the
  last files, even though the sender already got `FILE_RESULT ok`.
- The decoders for messages, frames, discovery packets, QR links and the handshake are fuzzed
  (`fuzz/`, `cargo +nightly fuzz run <target>`); no bugs found so far.
