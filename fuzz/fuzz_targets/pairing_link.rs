//! Pairing links come from a scanned QR code: any QR code at all.
#![no_main]

use fastfile_core::pairing::PairingInvite;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|link: &str| {
    if let Some(invite) = PairingInvite::parse(link) {
        let again = PairingInvite::parse(&invite.to_link()).expect("an accepted link re-encodes validly");
        assert_eq!(again.to_link(), invite.to_link());
    }
});
