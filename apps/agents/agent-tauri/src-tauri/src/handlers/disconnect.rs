use crate::handler::TauriAgentHandler;
use crate::handlers::upload::close_interrupted_uploads;

impl TauriAgentHandler {
    pub(crate) async fn handle_hub_disconnected(&self) {
        tracing::info!("Hub disconnected");

        // Clear WS sender
        *self
            .state
            .hub_sender
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;

        // Stop collectors
        self.state.telemetry_collector.stop().await;
        self.state.console_log_collector.stop().await;

        // Stop game log watchers/tailers
        #[cfg(target_os = "linux")]
        self.state.game_log_tailer.stop_all().await;

        close_interrupted_uploads(&self.app_handle, &self.state).await;

        *self.state.connected_hub.lock().await = None;
        self.emit_status_changed().await;
    }
}
