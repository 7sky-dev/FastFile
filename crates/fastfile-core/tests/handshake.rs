//! Handshake properties: mutual authentication, pinning, tamper detection.

use fastfile_core::crypto::Identity;
use fastfile_core::handshake::{HandshakeConfig, Role, handshake};
use fastfile_core::messages::{DeviceInfo, DeviceType, Message};
use fastfile_core::{Error, Fingerprint};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex, split};

fn device(alias: &str) -> DeviceInfo {
    DeviceInfo {
        alias: alias.into(),
        device_type: DeviceType::Desktop,
        platform: "test".into(),
        app_version: "0".into(),
    }
}

/// Runs both sides of a handshake over in-memory pipes. `tamper` sits on the
/// initiator → responder direction, like an attacker on the wire.
async fn run_pair(
    alice: &Identity,
    bob: &Identity,
    expected: Option<&Fingerprint>,
    tamper: impl FnMut(usize, &mut [u8]) + Send + 'static,
) -> (fastfile_core::Result<(String, Fingerprint)>, fastfile_core::Result<(String, Fingerprint)>) {
    let (alice_end, wire_in) = duplex(64 * 1024);
    let (wire_out, bob_end) = duplex(64 * 1024);
    tokio::spawn(relay(wire_in, wire_out, tamper));

    let (alice_device, bob_device) = (device("Alice"), device("Bob"));
    let (alice_read, alice_write) = split(alice_end);
    let (bob_read, bob_write) = split(bob_end);
    let initiator = handshake(
        alice_read,
        alice_write,
        HandshakeConfig {
            role: Role::Initiator,
            identity: alice,
            device: &alice_device,
            expected_fingerprint: expected,
        },
    );
    let responder = handshake(
        bob_read,
        bob_write,
        HandshakeConfig { role: Role::Responder, identity: bob, device: &bob_device, expected_fingerprint: None },
    );
    let (a, b) = tokio::join!(initiator, responder);
    let summarize = |result: fastfile_core::Result<_>| {
        result.map(|session: fastfile_core::handshake::Handshake<_, _>| (session.sas, session.peer.fingerprint))
    };
    (summarize(a), summarize(b))
}

/// Forwards bytes both ways between two pipes, letting `tamper` modify the forward direction.
async fn relay(a: DuplexStream, b: DuplexStream, mut tamper: impl FnMut(usize, &mut [u8]) + Send) {
    let (mut a_read, mut a_write) = split(a);
    let (mut b_read, mut b_write) = split(b);
    let backward = tokio::spawn(async move {
        let _ = tokio::io::copy(&mut b_read, &mut a_write).await;
        let _ = a_write.shutdown().await; // Propagate the close, so neither side waits for a timeout.
    });
    let mut buffer = vec![0u8; 64 * 1024];
    let mut offset = 0;
    while let Ok(n) = a_read.read(&mut buffer).await {
        if n == 0 {
            break;
        }
        tamper(offset, &mut buffer[..n]);
        offset += n;
        if b_write.write_all(&buffer[..n]).await.is_err() {
            break;
        }
    }
    let _ = b_write.shutdown().await;
    backward.abort();
}

fn no_tamper(_: usize, _: &mut [u8]) {}

#[tokio::test]
async fn both_sides_authenticate_and_agree_on_the_pairing_code() {
    let (alice, bob) = (Identity::generate(), Identity::generate());
    let (initiator, responder) = run_pair(&alice, &bob, None, no_tamper).await;
    let (alice_sas, alice_sees) = initiator.unwrap();
    let (bob_sas, bob_sees) = responder.unwrap();
    assert_eq!(alice_sees, bob.fingerprint());
    assert_eq!(bob_sees, alice.fingerprint());
    assert_eq!(alice_sas, bob_sas);
    assert_eq!(alice_sas.len(), 7);
}

#[tokio::test]
async fn a_pinned_fingerprint_must_match() {
    let (alice, bob) = (Identity::generate(), Identity::generate());
    let (ok, _) = run_pair(&alice, &bob, Some(&bob.fingerprint()), no_tamper).await;
    assert!(ok.is_ok());

    let someone_else = Identity::generate().fingerprint();
    let (refused, _) = run_pair(&alice, &bob, Some(&someone_else), no_tamper).await;
    assert!(matches!(refused, Err(Error::AuthenticationFailed(_))), "{refused:?}");
}

#[tokio::test]
async fn a_flipped_bit_in_an_encrypted_frame_is_detected() {
    let (alice, bob) = (Identity::generate(), Identity::generate());
    // Bytes 0..38 are the initiator's plaintext HELLO; everything after is its encrypted AUTH.
    let (_, responder) = run_pair(&alice, &bob, None, |offset, bytes| {
        let target = 60usize;
        if (offset..offset + bytes.len()).contains(&target) {
            bytes[target - offset] ^= 0x01;
        }
    })
    .await;
    assert!(matches!(responder, Err(Error::DecryptionFailed)), "{responder:?}");
}

#[tokio::test]
async fn a_low_order_ephemeral_key_is_refused() {
    let (alice, bob) = (Identity::generate(), Identity::generate());
    // Replace the initiator's ephemeral key (bytes 6..38) with the all-zero point.
    let (_, responder) = run_pair(&alice, &bob, None, |offset, bytes| {
        for (i, byte) in bytes.iter_mut().enumerate() {
            if (6..38).contains(&(offset + i)) {
                *byte = 0;
            }
        }
    })
    .await;
    assert!(matches!(responder, Err(Error::AuthenticationFailed(_))), "{responder:?}");
}

#[tokio::test]
async fn the_channel_carries_messages_both_ways() {
    let (alice, bob) = (Identity::generate(), Identity::generate());
    let (a, b) = duplex(64 * 1024);
    let (alice_device, bob_device) = (device("Alice"), device("Bob"));
    let (ar, aw) = split(a);
    let (br, bw) = split(b);
    let (initiator, responder) = tokio::join!(
        handshake(
            ar,
            aw,
            HandshakeConfig {
                role: Role::Initiator,
                identity: &alice,
                device: &alice_device,
                expected_fingerprint: None
            }
        ),
        handshake(
            br,
            bw,
            HandshakeConfig { role: Role::Responder, identity: &bob, device: &bob_device, expected_fingerprint: None }
        ),
    );
    let (mut initiator, mut responder) = (initiator.unwrap(), responder.unwrap());
    let ping = Message::Cancel { reason: "ping".into() };
    initiator.writer.send(&ping).await.unwrap();
    assert_eq!(responder.reader.receive().await.unwrap(), Some(ping));
    responder.writer.send_data(7, b"pong").await.unwrap();
    assert_eq!(
        initiator.reader.receive().await.unwrap(),
        Some(Message::Data { file_index: 7, chunk: b"pong".to_vec() })
    );
}
