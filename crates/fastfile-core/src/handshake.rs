//! The FastFile handshake: ephemeral X25519 key exchange, then mutual authentication with
//! long-term Ed25519 identity keys over the transcript (SIGMA-I style, similar to Noise XX).
//!
//! ```text
//! Initiator                                          Responder
//!   HELLO(v, eI)                        ──────────▶
//!                                       ◀──────────  HELLO(v, eR)
//!   both: ss = X25519(e, e'), th = SHA-256(label || eI || eR)
//!         kI→R || kR→I = HKDF-SHA256(ss, salt = th, "FastFile/1 traffic keys")
//!                                       ◀══════════  AUTH(idR, Sig_idR("… responder auth" || th || idR))
//!   AUTH(idI, Sig_idI("… initiator auth" || th || idI))  ══════════▶
//!   SAS = HKDF(ss, salt = SHA-256(th || idI || idR), "FastFile/1 sas") mod 10^6
//! ```
//!
//! AUTH already travels encrypted, and the initiator only reveals its identity after verifying
//! the responder. See `docs/SECURITY.md` for the reasoning.

use tokio::io::{AsyncRead, AsyncWrite};
use x25519_dalek::{EphemeralSecret, PublicKey};
use zeroize::Zeroizing;

use crate::channel::{ChannelReader, ChannelWriter};
use crate::constants::{HANDSHAKE_TIMEOUT, PROTOCOL_LABEL, PROTOCOL_VERSION};
use crate::crypto::{
    DirectionalCipher, Fingerprint, Identity, KEY_LENGTH, derive_sas, hkdf_sha256, sha256, verify_signature,
};
use crate::error::{Error, Result};
use crate::frame::{read_frame, write_frame};
use crate::messages::{DeviceInfo, Message};

const HELLO_TYPE: u8 = 0x01;
const HELLO_LENGTH: usize = 2 + KEY_LENGTH;

/// The side that opens the connection (the sender) is the initiator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Initiator,
    Responder,
}

impl Role {
    fn label(self) -> &'static str {
        match self {
            Self::Initiator => "initiator",
            Self::Responder => "responder",
        }
    }

    fn peer(self) -> Self {
        match self {
            Self::Initiator => Self::Responder,
            Self::Responder => Self::Initiator,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HandshakeConfig<'a> {
    pub role: Role,
    pub identity: &'a Identity,
    pub device: &'a DeviceInfo,
    /// If set, the handshake fails unless the peer proves it owns this identity
    /// (fingerprint pinning for trusted devices, or the fingerprint a device announced).
    pub expected_fingerprint: Option<&'a Fingerprint>,
}

/// Who is on the other end, proven by the handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerIdentity {
    pub public_key: [u8; 32],
    pub fingerprint: Fingerprint,
    pub device: DeviceInfo,
}

#[derive(Debug)]
pub struct Handshake<R, W> {
    pub reader: ChannelReader<R>,
    pub writer: ChannelWriter<W>,
    pub peer: PeerIdentity,
    /// Six-digit code to compare on both screens when pairing a new device.
    pub sas: String,
}

/// Runs the handshake over a connection split into its read and write halves.
pub async fn handshake<R, W>(reader: R, writer: W, config: HandshakeConfig<'_>) -> Result<Handshake<R, W>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    tokio::time::timeout(HANDSHAKE_TIMEOUT, run(reader, writer, config))
        .await
        .map_err(|_| Error::Timeout("the handshake"))?
}

async fn run<R, W>(mut reader: R, mut writer: W, config: HandshakeConfig<'_>) -> Result<Handshake<R, W>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let HandshakeConfig { role, identity, device, .. } = config;

    // 1. Ephemeral key exchange, in the clear.
    let ephemeral = EphemeralSecret::random();
    let own_ephemeral = PublicKey::from(&ephemeral).to_bytes();
    let hello = [&[HELLO_TYPE, PROTOCOL_VERSION][..], &own_ephemeral].concat();
    let peer_ephemeral = if role == Role::Initiator {
        write_frame(&mut writer, &hello).await?;
        decode_hello(read_frame(&mut reader).await?)?
    } else {
        let peer = decode_hello(read_frame(&mut reader).await?)?;
        write_frame(&mut writer, &hello).await?;
        peer
    };

    // `diffie_hellman` consumes the ephemeral secret; it is zeroized when dropped.
    let shared = ephemeral.diffie_hellman(&PublicKey::from(peer_ephemeral));
    if !shared.was_contributory() {
        // A low-order point forces a predictable secret. Refuse rather than encrypt with it.
        return Err(Error::AuthenticationFailed("the peer sent an invalid ephemeral key".into()));
    }

    let (initiator_ephemeral, responder_ephemeral) = ordered(role, own_ephemeral, peer_ephemeral);
    let transcript = sha256(&[PROTOCOL_LABEL.as_bytes(), &initiator_ephemeral, &responder_ephemeral].concat());
    let mut keys = Zeroizing::new([0u8; 2 * KEY_LENGTH]);
    hkdf_sha256(shared.as_bytes(), &transcript, label("traffic keys").as_bytes(), keys.as_mut());
    let initiator_to_responder: &[u8; KEY_LENGTH] = keys[..KEY_LENGTH].try_into().expect("32 bytes");
    let responder_to_initiator: &[u8; KEY_LENGTH] = keys[KEY_LENGTH..].try_into().expect("32 bytes");
    let (send_key, receive_key) = match role {
        Role::Initiator => (initiator_to_responder, responder_to_initiator),
        Role::Responder => (responder_to_initiator, initiator_to_responder),
    };
    let mut reader = ChannelReader::new(reader, DirectionalCipher::new(receive_key));
    let mut writer = ChannelWriter::new(writer, DirectionalCipher::new(send_key));

    // 2. Mutual authentication, encrypted. The responder proves itself first.
    let own_auth = Message::Auth {
        identity_key: hex::encode(identity.public_key()),
        signature: hex::encode(identity.sign(&auth_payload(role, &transcript, &identity.public_key()))),
        device: device.clone(),
    };
    if role == Role::Responder {
        writer.send(&own_auth).await?;
    }
    let peer = verify_auth(reader.expect().await?, role.peer(), &transcript, config.expected_fingerprint)?;
    if role == Role::Initiator {
        writer.send(&own_auth).await?;
    }

    let (initiator_id, responder_id) = ordered(role, identity.public_key(), peer.public_key);
    let mut sas_key = [0u8; 4];
    hkdf_sha256(
        shared.as_bytes(),
        &sha256(&[&transcript[..], &initiator_id, &responder_id].concat()),
        label("sas").as_bytes(),
        &mut sas_key,
    );

    Ok(Handshake { reader, writer, peer, sas: derive_sas(sas_key) })
}

fn label(purpose: &str) -> String {
    format!("{PROTOCOL_LABEL} {purpose}")
}

/// Orders a (ours, theirs) pair as (initiator's, responder's).
fn ordered<T>(role: Role, own: T, peer: T) -> (T, T) {
    match role {
        Role::Initiator => (own, peer),
        Role::Responder => (peer, own),
    }
}

fn auth_payload(role: Role, transcript: &[u8; 32], identity_key: &[u8; 32]) -> Vec<u8> {
    [label(&format!("{} auth", role.label())).as_bytes(), transcript, identity_key].concat()
}

fn verify_auth(
    message: Message,
    peer_role: Role,
    transcript: &[u8; 32],
    expected: Option<&Fingerprint>,
) -> Result<PeerIdentity> {
    let Message::Auth { identity_key, signature, device } = message else {
        return Err(Error::violation(format!("expected AUTH, got {}", message.name())));
    };
    // Lengths and hex were validated when the message was decoded.
    let public_key: [u8; 32] = hex::decode(identity_key)
        .ok()
        .and_then(|k| k.try_into().ok())
        .ok_or_else(|| Error::violation("bad identity key"))?;
    let signature: [u8; 64] =
        hex::decode(signature).ok().and_then(|s| s.try_into().ok()).ok_or_else(|| Error::violation("bad signature"))?;

    if !verify_signature(&public_key, &auth_payload(peer_role, transcript, &public_key), &signature) {
        return Err(Error::AuthenticationFailed("the peer's signature is invalid".into()));
    }
    let fingerprint = Fingerprint::of(&public_key);
    if expected.is_some_and(|expected| *expected != fingerprint) {
        return Err(Error::AuthenticationFailed("the device is not the one expected (fingerprint mismatch)".into()));
    }
    Ok(PeerIdentity { public_key, fingerprint, device })
}

fn decode_hello(frame: Option<Vec<u8>>) -> Result<[u8; 32]> {
    let frame = frame.ok_or(Error::ConnectionClosed)?;
    if frame.len() != HELLO_LENGTH || frame[0] != HELLO_TYPE {
        return Err(Error::violation("malformed HELLO"));
    }
    if frame[1] != PROTOCOL_VERSION {
        return Err(Error::VersionMismatch { peer: frame[1], ours: PROTOCOL_VERSION });
    }
    Ok(frame[2..].try_into().expect("length checked"))
}
