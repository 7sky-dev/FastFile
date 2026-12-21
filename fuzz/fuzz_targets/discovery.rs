//! Discovery packets arrive by UDP from anyone on the network, before any authentication.
#![no_main]

use fastfile_core::discovery::DiscoveryPacket;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    if let Some(packet) = DiscoveryPacket::decode(bytes) {
        assert!(DiscoveryPacket::decode(&packet.encode()).is_some(), "an accepted packet re-encodes validly");
    }
});
