//! Fuzzes decoding of hub <-> agent WebSocket frames: the JSON envelope with
//! its payloads, and the binary frame (length-prefixed JSON header + data).
#![no_main]

use capydeploy_protocol::Message;
use capydeploy_protocol::console_log::ConsoleLogBatch;
use capydeploy_protocol::messages as m;
use capydeploy_protocol::telemetry::TelemetryData;
use libfuzzer_sys::fuzz_target;

/// Tries to read the payload as each listed type; errors are fine, panics are not.
macro_rules! try_payloads {
    ($msg:expr, $($ty:ty),+ $(,)?) => {
        $( let _ = $msg.parse_payload::<$ty>(); )+
    };
}

fuzz_target!(|data: &[u8]| {
    let _ = capydeploy_agent_server::parse_binary_message(data);

    let Ok(msg) = serde_json::from_slice::<Message>(data) else {
        return;
    };

    try_payloads!(
        msg,
        serde_json::Value,
        m::HubConnectedRequest,
        m::PairConfirmRequest,
        m::InitUploadRequestFull,
        m::UploadChunkRequestFull,
        m::CompleteUploadRequestFull,
        m::CancelUploadRequest,
        m::CreateShortcutRequest,
        m::DeleteShortcutRequest,
        m::DeleteGameRequest,
        m::ApplyArtworkRequest,
        m::SetConsoleLogFilterRequest,
        m::SetConsoleLogEnabledRequest,
        m::SetGameLogWrapperRequest,
        m::FsListRequest,
        m::FsMkdirRequest,
        m::FsRenameRequest,
        m::FsCopyRequest,
        m::FsDeleteRequest,
        m::FsDownloadRequest,
        m::FsUploadRequest,
        m::InfoResponse,
        m::ShortcutsListResponse,
        m::FsListResponse,
        m::UploadProgressEvent,
        TelemetryData,
        ConsoleLogBatch,
    );

    // A decoded envelope must encode again, and that encoding must decode.
    let encoded = serde_json::to_vec(&msg);
    assert!(encoded.is_ok(), "a decoded message must encode");
    if let Ok(bytes) = encoded {
        assert!(serde_json::from_slice::<Message>(&bytes).is_ok());
    }
});
