//! Every message a peer sends after the handshake goes through `Message::decode` (DATA_ZSTD
//! included, which decompresses). It must reject garbage without panicking or allocating much,
//! and whatever it accepts must survive a round trip.
#![no_main]

use fastfile_core::messages::Message;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    if let Ok(message) = Message::decode(bytes.to_vec()) {
        // DATA_ZSTD decodes to plain DATA, so re-encoding gives DATA: compare the decoded form.
        let again = Message::decode(message.encode()).expect("an accepted message re-encodes validly");
        assert_eq!(again, message);
    }
});
