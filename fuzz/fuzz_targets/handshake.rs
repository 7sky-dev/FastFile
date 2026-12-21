//! A device answering a connection: whatever the other side sends, the handshake must fail
//! cleanly (or time out), never panic.
#![no_main]

use std::sync::LazyLock;

use fastfile_core::crypto::Identity;
use fastfile_core::handshake::{HandshakeConfig, Role, handshake};
use fastfile_core::messages::{DeviceInfo, DeviceType};
use libfuzzer_sys::fuzz_target;
use tokio::io::AsyncWriteExt;

static IDENTITY: LazyLock<Identity> = LazyLock::new(|| Identity::from_secret(&[7; 32]));

fuzz_target!(|bytes: &[u8]| {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(async {
        let device = DeviceInfo {
            alias: "fuzz".into(),
            device_type: DeviceType::Desktop,
            platform: "fuzz".into(),
            app_version: "0".into(),
        };
        let (mut attacker, responder) = tokio::io::duplex(1 << 20);
        attacker.write_all(bytes).await.unwrap();
        attacker.shutdown().await.unwrap();
        let (reader, writer) = tokio::io::split(responder);
        let config =
            HandshakeConfig { role: Role::Responder, identity: &IDENTITY, device: &device, expected_fingerprint: None };
        // The input ends, so this never waits for the timeout. Random bytes cannot carry a valid signature over our fresh key share.
        assert!(handshake(reader, writer, config).await.is_err());
    });
});
