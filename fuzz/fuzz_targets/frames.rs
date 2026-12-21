//! The length-prefixed framing is the first thing that reads bytes from the network.
#![no_main]

use fastfile_core::frame::read_frame;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    runtime.block_on(async {
        let mut reader = bytes;
        let mut total = 0;
        while let Ok(Some(frame)) = read_frame(&mut reader).await {
            total += frame.len() + 4;
        }
        assert!(total <= bytes.len());
    });
});
