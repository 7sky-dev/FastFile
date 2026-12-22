//! Writes the TypeScript types for everything the UI receives from Rust into
//! `apps/desktop/src/lib/bindings/`. Run `cargo test -p fastfile-desktop export_bindings` after
//! changing a serialised type; CI fails if the committed files are out of date.

use std::path::Path;

use fastfile_core::discovery::DiscoveredPeer;
use fastfile_core::home::KeyLocation;
use fastfile_core::progress::Progress;
use fastfile_core::{SendState, SendSummary};
use ts_rs::{Config, TS};

use crate::commands::{
    Identity, PairingQr, PairingRequestEvent, SendProgressEvent, SendStateEvent, TransferError, TrustedDevice,
};
use crate::history::{Direction, HistoryEntry, Outcome};
use crate::settings::Settings;
use crate::state::{
    IncomingDetailsEvent, IncomingRequestEvent, ReceiveCompletedEvent, ReceiveFailedEvent, ReceiveProgressEvent,
};
use crate::texts::LanguageChoice;
use crate::updater::{UpdateError, UpdateInfo, UpdateProgressEvent};

#[test]
fn export_bindings() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/lib/bindings");
    // u64 sizes stay well below 2^53, so plain numbers are exact and much easier to use.
    let config = Config::default().with_large_int("number").with_out_dir(&directory);
    let results = [
        DiscoveredPeer::export_all(&config),
        Identity::export_all(&config),
        KeyLocation::export_all(&config),
        Progress::export_all(&config),
        SendState::export_all(&config),
        SendSummary::export_all(&config),
        TransferError::export_all(&config),
        TrustedDevice::export_all(&config),
        Settings::export_all(&config),
        LanguageChoice::export_all(&config),
        IncomingRequestEvent::export_all(&config),
        IncomingDetailsEvent::export_all(&config),
        ReceiveProgressEvent::export_all(&config),
        ReceiveCompletedEvent::export_all(&config),
        ReceiveFailedEvent::export_all(&config),
        PairingRequestEvent::export_all(&config),
        SendStateEvent::export_all(&config),
        SendProgressEvent::export_all(&config),
        PairingQr::export_all(&config),
        HistoryEntry::export_all(&config),
        Direction::export_all(&config),
        Outcome::export_all(&config),
        UpdateInfo::export_all(&config),
        UpdateProgressEvent::export_all(&config),
        UpdateError::export_all(&config),
    ];
    for result in results {
        result.expect("TypeScript bindings are written");
    }
}
