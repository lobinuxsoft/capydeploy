//! Fuzzes the TCP data-channel wire decoding, in the order a receiver reads it:
//! token, then file headers with their data and checksum until the end marker,
//! then the transfer ack.
#![no_main]

use capydeploy_data_channel::wire;
use libfuzzer_sys::fuzz_target;
use tokio::io::AsyncReadExt;

/// Upper bound on files read per input, so a fuzz case stays fast.
const MAX_FILES: usize = 64;

fuzz_target!(|data: &[u8]| {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().build() else {
        return;
    };
    rt.block_on(async {
        let mut reader = data;
        if wire::read_token(&mut reader).await.is_err() {
            return;
        }
        let _ = capydeploy_data_channel::validate_token(
            &String::from_utf8_lossy(data.get(..wire::TOKEN_LEN).unwrap_or_default()),
            "00000000000000000000000000000000",
        );
        let _ = wire::read_auth_response(&mut reader).await;

        for _ in 0..MAX_FILES {
            let header = match wire::read_file_header(&mut reader).await {
                Ok(Some(h)) => h,
                Ok(None) => {
                    let _ = wire::read_transfer_ack(&mut reader).await;
                    return;
                }
                Err(_) => return,
            };
            // Skip the file body without allocating `file_size` bytes.
            let mut body = (&mut reader).take(header.file_size);
            if tokio::io::copy(&mut body, &mut tokio::io::sink())
                .await
                .is_err()
            {
                return;
            }
            if wire::read_file_checksum(&mut reader).await.is_err() {
                return;
            }
        }
    });
});
