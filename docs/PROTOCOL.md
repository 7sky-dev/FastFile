# FastFile protocol v1

The specification of what goes over the wire. Reference implementation: `crates/fastfile-core`.
The protocol does not depend on the language: the first implementation, in TypeScript, and the
current one, in Rust, exchanged files in both directions.
All multi-byte numbers are big-endian.

## 1. Device discovery (UDP multicast)

- Group `239.255.77.77`, port `53317`, TTL = 1 (packets never leave the local network).
- Body: UTF-8 JSON, max 2 KiB, validated after parsing (`DiscoveryPacket::decode`). Anything that does
  not fit is silently ignored.

```json
{
  "protocol": "fastfile",
  "version": 1,
  "kind": "announce",
  "fingerprint": "3f9a12c4…(64 hex)",
  "port": 41873,
  "device": {
    "alias": "Anna's Desktop",
    "deviceType": "desktop",
    "platform": "win32",
    "appVersion": "0.1.0"
  }
}
```

| `kind`     | When                                                                                   | Reaction                                      |
| ---------- | -------------------------------------------------------------------------------------- | --------------------------------------------- |
| `announce` | every 3 s and in answer to `query`, only while the device accepts files (`port ≠ null`) | add or refresh the device                    |
| `query`    | when a search starts                                                                   | receivers answer with `announce` at once      |
| `goodbye`  | on shutdown                                                                            | remove the device without waiting for the TTL (10 s) |

Packets are sent from a separate socket on every IPv4 interface (Wi-Fi + Ethernet + VPN), and the
receiver joins the group on every interface. A receiver keeps at most 64 devices and answers `query`
at most once per second. **Discovery is not authenticated**: the fingerprint in a packet is only a hint
that the handshake verifies later (`expectedFingerprint`).

## 2. Frames (TCP)

```
┌──────────────┬────────────────────────────┐
│ length: u32  │ body: length bytes          │   length ≤ 1 MiB
└──────────────┴────────────────────────────┘
```

Before the handshake, `body` is a plaintext HELLO. After it, `body = AES-256-GCM(direction_key, nonce, message, aad = length header)`, i.e. ciphertext + a 16-byte tag.

**Nonce** (96 bits) = `0x00000000 ‖ counter_u64`. The counter starts at 0 for each direction and grows
by 1 per frame. It is never sent, so a replayed, lost or reordered frame fails tag verification. Each
direction has its own key, so equal counter values never collide.

## 3. Handshake

Notation: `I` – initiator (sender), `R` – responder (receiver), `e` – ephemeral X25519 keys,
`id` – long-term Ed25519 identity keys, `L = "FastFile/1"`.

```
I → R   HELLO   0x01 ‖ version(1) ‖ eI (32 B)                         [plaintext]
R → I   HELLO   0x01 ‖ version(1) ‖ eR (32 B)                         [plaintext]

        ss  = X25519(e_own, e_peer)             ; reject if ss == 0³²
        th  = SHA-256(L ‖ eI ‖ eR)              ; transcript hash
        k   = HKDF-SHA256(ikm = ss, salt = th, info = L ‖ " traffic keys", 64 B)
        kI→R = k[0..32],  kR→I = k[32..64]

R → I   AUTH { identityKey: idR, signature: Sign_idR(L ‖ " responder auth" ‖ th ‖ idR), device }  [encrypted]
        I verifies the signature; if expectedFingerprint is set, it checks SHA-256(idR)
I → R   AUTH { identityKey: idI, signature: Sign_idI(L ‖ " initiator auth" ‖ th ‖ idI), device }  [encrypted]
        R verifies the signature

        SAS = HKDF(ss, salt = SHA-256(th ‖ idI ‖ idR), info = L ‖ " sas", 4 B) mod 10⁶  → "482 913"
```

Properties:

- **Confidentiality and forward secrecy:** session keys depend only on the ephemeral `e` keys, which
  are wiped after the handshake. A stolen identity key cannot decrypt transfers recorded earlier.
- **Mutual authentication:** each side signs the transcript (both ephemeral keys) with its identity
  key. The role label in the signature blocks reflection attacks.
- **Identity hiding:** AUTH is already encrypted; the initiator reveals itself only after verifying
  the responder.
- **MITM protection:** an attacker has to run two separate handshakes, so the two sides see different
  SAS codes or a different fingerprint. Trusted devices are pinned by fingerprint.
- **Order with a new device:** the initiator sends OFFER right after the handshake, so the receiver
  shows the SAS code in the offer dialog while the initiator's user compares it at the same time.
  Until the initiator's user confirms the code, the receiver knows only file names and sizes: the text
  and photo previews (DETAILS) and every byte of every file wait for that confirmation (file data also
  waits for ACCEPT). A MITM that relays traffic until the codes are compared therefore sees neither the
  text nor the thumbnails. A refusal on either side ends the transfer (CANCEL / REJECT).
- Handshake timeout: 10 s. The first message after it (OFFER or PAIR) must also arrive within 10 s,
  and 150 s without any frame drops the connection. A receiver handles at most 4 connections at once,
  at most 2 of them from one IP address; extra ones are closed immediately.

## 4. Application messages

`message = type: u8 ‖ payload`.

| Code   | Type        | Direction | Payload                                                    |
| ------ | ----------- | --------- | ---------------------------------------------------------- |
| `0x02` | AUTH        | both      | JSON (above)                                               |
| `0x10` | OFFER       | I → R     | `{ transferId, files: [{ index, name, size, mimeType?, modified? }], details?: true, compression?: ["zstd"] }` |
| `0x1A` | DETAILS     | I → R     | `{ transferId, text?, previews?: [{ fileIndex, jpeg }] }` (`jpeg` = base64)    |
| `0x11` | ACCEPT      | R → I     | `{ transferId, resume?: [{ fileIndex, offset }], compression?: "zstd" }` |
| `0x12` | REJECT      | R → I     | `{ transferId, reason }`                                   |
| `0x13` | DATA        | I → R     | **binary:** `fileIndex: u32 ‖ bytes (≤ 128 KiB)`           |
| `0x14` | FILE_END    | I → R     | `{ fileIndex, sha256 }`                                    |
| `0x15` | FILE_RESULT | R → I     | `{ fileIndex, ok, error? }`                                |
| `0x16` | CANCEL      | both      | `{ reason }`                                               |
| `0x17` | PAIR        | I → R     | `{ token }` (16 bytes hex, from the QR code)               |
| `0x18` | PAIRED      | R → I     | `{}`                                                       |
| `0x19` | DATA_ZSTD   | I → R     | **binary:** `fileIndex: u32 ‖ one zstd frame` (≤ 128 KiB after decompression) |

## 5. Transfer flow

```
I: OFFER                      ─▶
I: DETAILS                    ─▶  (when OFFER.details; before or after ACCEPT, always before DATA)
                              ◀─  ACCEPT | REJECT       (a human decision, 120 s limit on I's side)
for i = 0..n-1:
I: DATA(i) × k                ─▶  R: checks order and size, computes SHA-256, writes to .part
I: FILE_END(i, sha256)        ─▶  R: compares the hash (in constant time), rename .part → name
                              ◀─  FILE_RESULT(i, ok)    (may arrive while file i+1 is already flowing…)
CANCEL ◀─▶ at any moment; the other side cleans up and closes the connection
```

**Pipelining.** The sender does not wait for `FILE_RESULT(i)` before file `i+1`: it can have up to 64
unconfirmed files at once and only then waits. The receiver sends `FILE_RESULT` in file order once a
file is on disk (up to 8 files are committed in parallel), also while it waits for the sender's next
message. This way thousands of small files do not pay one RTT per file. The sender counts the transfer
as successful only after every `FILE_RESULT`. The receiver creates nothing on disk until the first
message of a given file (DATA or FILE_END) arrives.

**DETAILS: text and photo previews.** An OFFER with `details: true` announces one DETAILS message with
whatever the offer carries besides the file list:

- `text`: a message (a note, a link, clipboard contents) of up to 100,000 bytes of UTF-8, not empty. An
  offer must have `details: true` or between 1 and 10,000 files; text alone is `files: []` + DETAILS,
  and after ACCEPT such a transfer ends at once (no DATA and no FILE_RESULT).
- `previews`: thumbnails of the offer's photos (jpg/png/webp/gif), at most 12, in file order, each a
  JPEG of up to 48 KiB (longest side 256 px, rotated according to EXIF) encoded as base64. The receiver
  checks the base64, the JPEG header (`FF D8 FF`), the size, and that `fileIndex` points to an offered
  file. The sender makes the thumbnails in parallel after sending OFFER and skips whatever is not ready
  within 3 s. If text with thumbnails would not fit in a frame (1 MiB), the last thumbnails are dropped.

To a trusted device the sender sends DETAILS as soon as they are ready (usually after a few dozen ms,
so the decision dialog shows them right away). To a new device it sends them only after its user
confirms the code (§3), which may happen after ACCEPT: the receiver then waits for DETAILS before the
first file. Any other message in that place, or a second DETAILS, is a protocol violation.

**Compression.** The sender may propose `compression: ["zstd"]` in OFFER; a receiver that supports it
answers `compression: "zstd"` in ACCEPT. Older versions skip unknown fields, so both sides simply fall
back to plain DATA. Once agreed, the sender may send any chunk as DATA_ZSTD (one zstd frame per chunk,
level 1) or as plain DATA: it compresses only what shrinks by at least 1/8, skips files whose
extensions are already compressed (jpg, mp4, zip…), and after 3 failed attempts in a row pauses for 64
chunks. The receiver decompresses a chunk with a 128 KiB limit (a larger result or a broken frame is a
`PROTOCOL_VIOLATION`, so a small frame cannot force a large allocation). Size, progress and SHA-256
always refer to the **original** bytes of the file. Compression sits under encryption (zstd first,
then AES-GCM).

**File names and folders.** `name` is a relative path with `/` as the separator (max 1024 characters),
e.g. `Photos/2026/photo.jpg`; a single file just has its name. The sender sends a folder as the list of
its files (recursively, without symbolic links, sorted). The receiver does not trust the path: each
segment is sanitized separately, `""`, `.`, `..` segments and drive letters (`C:`) are rejected, the
depth is limited to 32, and the result always lands inside the download folder. Existing files are
never overwritten (`name (1).ext`).

A receiver handles up to 4 connections at once (each with its own handshake and keys); further ones
are closed immediately, before they use up resources.

**Resuming.** An interrupted transfer (dropped connection, closed app, cancellation by the sender)
leaves a hidden `.name.<key>.fastfile-part` file on the receiver. The key is the first 8 bytes of
`SHA-256("FastFile/1/resume" ‖ sender fingerprint ‖ name ‖ size ‖ modified)`, where `modified` is the
source file's modification time in ms (a sender that does not send it does not support resuming, so
older versions keep working). When the same sender offers the same file again, the receiver lists
`resume: [{ fileIndex, offset }]` in ACCEPT (indices ascending, `offset` ≤ `size`, checked by the
sender), and the sender sends DATA only from `offset`. Both sides read the first `offset` bytes locally
and feed them into SHA-256, so FILE_END still verifies the **whole** file: if the content changed
despite the same modification time, the result is `INTEGRITY_CHECK_FAILED`, the receiver deletes the
`.part`, and the next attempt starts from zero. The receiver does not keep the file when it cancelled
itself or when a security or protocol error occurred. Unused `.part` files are removed after 7 days
when the receiver starts. Only one transfer at a time may write to a given `.part` file.

**QR pairing.** Instead of comparing 6 digits, the computer can show a QR code with the link

```
fastfile://pair?a=192.168.1.20,10.0.0.5&p=53318&f=<fingerprint hex>&t=<token hex>
```

(`a`: up to 4 IPv4 addresses, `p`: TCP port, `f`: the computer's fingerprint, `t`: 16 random bytes).
The invitation is single-use and valid for 10 minutes. After scanning, the phone tries the addresses in
turn, **pins the fingerprint from the code** in the handshake (a different key on the other side ends
in `AUTHENTICATION_FAILED`), and then sends `PAIR { token }` instead of OFFER. The computer compares
the token in constant time, invalidates the invitation, saves the phone as trusted and answers
`PAIRED`; then the phone saves the computer as well. The QR code carries over a visual channel the
same thing an SAS comparison gives: certainty about whose key is on the other side. The token proves
that the phone really saw the screen.

The receiver rejects (ProtocolViolation): DATA for a file other than the current one, more bytes than
in OFFER, FILE_END with a mismatched size, file numbering other than `0..n-1`, control and bidi
characters (U+061C, U+200E/F, U+202A–U+202E, U+2066–U+2069) in file and device names, and a thumbnail
for a file without a photo extension (jpg, jpeg, png, webp, gif).

## 6. Errors

`PROTOCOL_VIOLATION`, `VERSION_MISMATCH`, `AUTHENTICATION_FAILED`, `DECRYPTION_FAILED`,
`INTEGRITY_CHECK_FAILED`, `REJECTED`, `CANCELLED`, `TIMEOUT`, `CONNECTION_CLOSED`
(the `Error` enum in `error.rs`; cancellation by the other side is a separate `PeerCancelled` variant).
For interfaces, `Error::kind()` gives a coarse category (`rejected`, `cancelled`, `peer-cancelled`,
`timeout`, `connection`, `security`, `protocol`), which lets the UI tell e.g. a refusal from an attack.

## 7. Versioning

The `version` byte in HELLO. A version mismatch ends in `VERSION_MISMATCH` before anything else is
exchanged. Backward-compatible changes (new optional JSON fields) do not change the version.
