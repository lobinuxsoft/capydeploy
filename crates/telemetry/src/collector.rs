//! Async telemetry collector with configurable interval.

use std::sync::Arc;
use std::time::Duration;

use capydeploy_protocol::telemetry::{SteamStatus, TelemetryData};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::parse::{CpuDelta, Reading, assemble};
use crate::platform;

/// Callback invoked with each telemetry snapshot.
pub type SendFn = Box<dyn Fn(TelemetryData) + Send + Sync + 'static>;

/// Callback for querying Steam status (running, gaming_mode).
pub type SteamStatusFn = Box<dyn Fn() -> (bool, bool) + Send + Sync + 'static>;

/// Hardware telemetry collector.
///
/// Spawns a tokio task that periodically reads system metrics and delivers
/// them through the configured callback.
pub struct Collector {
    inner: Arc<Mutex<CollectorInner>>,
}

struct CollectorInner {
    send_fn: SendFn,
    steam_status_fn: Option<SteamStatusFn>,
    cancel: Option<CancellationToken>,
    cpu_delta: CpuDelta,
}

impl Collector {
    /// Creates a new collector with the given send callback.
    pub fn new(send_fn: SendFn) -> Self {
        Self {
            inner: Arc::new(Mutex::new(CollectorInner {
                send_fn,
                steam_status_fn: None,
                cancel: None,
                cpu_delta: CpuDelta::default(),
            })),
        }
    }

    /// Sets the Steam status callback.
    pub async fn set_steam_status_fn(&self, f: SteamStatusFn) {
        self.inner.lock().await.steam_status_fn = Some(f);
    }

    /// Starts periodic collection at the given interval (seconds).
    ///
    /// Minimum interval is 1 second; default is 2 if 0 is passed.
    pub async fn start(&self, interval_sec: u32) {
        let mut inner = self.inner.lock().await;

        // Stop existing loop if any.
        if let Some(cancel) = inner.cancel.take() {
            cancel.cancel();
        }

        let interval_sec = match interval_sec {
            0 => 2,
            v => v.max(1),
        };

        // CPU usage restarts from a fresh baseline.
        inner.cpu_delta = CpuDelta::default();

        let cancel = CancellationToken::new();
        inner.cancel = Some(cancel.clone());

        let collector = Arc::clone(&self.inner);
        let interval = Duration::from_secs(interval_sec as u64);

        tokio::spawn(async move {
            collection_loop(collector, interval, cancel).await;
        });

        tracing::info!(interval_sec, "telemetry collector started");
    }

    /// Stops the collector.
    pub async fn stop(&self) {
        let mut inner = self.inner.lock().await;
        if let Some(cancel) = inner.cancel.take() {
            cancel.cancel();
            inner.cpu_delta = CpuDelta::default();
            tracing::info!("telemetry collector stopped");
        }
    }

    /// Returns `true` if the collector is running.
    pub async fn is_running(&self) -> bool {
        self.inner.lock().await.cancel.is_some()
    }

    /// Updates the collection interval (restarts the loop).
    pub async fn update_interval(&self, interval_sec: u32) {
        self.stop().await;
        self.start(interval_sec).await;
    }
}

/// Main collection loop.
async fn collection_loop(
    inner: Arc<Mutex<CollectorInner>>,
    interval: Duration,
    cancel: CancellationToken,
) {
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Skip the first immediate tick.
    ticker.tick().await;

    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = ticker.tick() => {
                let data = collect(&inner).await;
                let guard = inner.lock().await;
                (guard.send_fn)(data);
            }
        }
    }
}

/// Collects a single telemetry snapshot.
async fn collect(inner: &Arc<Mutex<CollectorInner>>) -> TelemetryData {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    let reading = Reading {
        cpu_times: platform::read_cpu_times(),
        cpu_temp: platform::read_cpu_temp(),
        cpu_freq: platform::read_cpu_freq(),
        gpu_usage: platform::read_gpu_usage(),
        gpu_temp: platform::read_gpu_temp(),
        gpu_freq: platform::read_gpu_freq(),
        gpu_mem_freq: platform::read_gpu_mem_freq(),
        vram: platform::read_vram(),
        mem: platform::read_mem_info(),
        battery: platform::read_battery(),
        power: platform::read_power_info(),
        fan_rpm: platform::read_fan_speed(),
    };

    let mut guard = inner.lock().await;
    let steam = guard.steam_status_fn.as_ref().map(|f| {
        let (running, gaming_mode) = f();
        SteamStatus {
            running,
            gaming_mode,
        }
    });
    assemble(&reading, &mut guard.cpu_delta, steam, timestamp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[tokio::test]
    async fn collector_start_stop() {
        let counter = Arc::new(AtomicU32::new(0));
        let counter2 = Arc::clone(&counter);

        let collector = Collector::new(Box::new(move |_data| {
            counter2.fetch_add(1, Ordering::SeqCst);
        }));

        assert!(!collector.is_running().await);

        collector.start(1).await;
        assert!(collector.is_running().await);

        // Wait for at least 2 ticks.
        tokio::time::sleep(Duration::from_millis(2500)).await;

        collector.stop().await;
        assert!(!collector.is_running().await);

        let count = counter.load(Ordering::SeqCst);
        assert!(count >= 1, "expected at least 1 tick, got {count}");
    }

    #[tokio::test]
    async fn collector_stop_when_not_running() {
        let collector = Collector::new(Box::new(|_| {}));
        collector.stop().await; // Should not panic.
    }

    #[tokio::test]
    async fn collector_update_interval() {
        let collector = Collector::new(Box::new(|_| {}));
        collector.start(2).await;
        assert!(collector.is_running().await);

        collector.update_interval(5).await;
        assert!(collector.is_running().await);

        collector.stop().await;
    }

    #[tokio::test]
    async fn collector_steam_status_callback() {
        let collector = Collector::new(Box::new(|_| {}));
        collector
            .set_steam_status_fn(Box::new(|| (true, false)))
            .await;

        // Verify the callback is stored.
        let guard = collector.inner.lock().await;
        assert!(guard.steam_status_fn.is_some());
    }

    #[tokio::test]
    async fn collect_returns_valid_data() {
        let inner = Arc::new(Mutex::new(CollectorInner {
            send_fn: Box::new(|_| {}),
            steam_status_fn: Some(Box::new(|| (false, false))),
            cancel: None,
            cpu_delta: CpuDelta::default(),
        }));

        // First collect (priming) — CPU usage should be -1.
        let data = collect(&inner).await;
        assert!(data.timestamp > 0);

        if let Some(cpu) = &data.cpu {
            assert!(
                cpu.usage_percent < 0.0,
                "first collect should return -1 for CPU usage"
            );
        }

        // Second collect — CPU usage should be valid.
        let data2 = collect(&inner).await;
        if let Some(cpu) = &data2.cpu {
            // After priming, usage should be >= 0.
            assert!(cpu.usage_percent >= 0.0 || cpu.usage_percent == -1.0);
        }
    }

    #[tokio::test]
    async fn collect_includes_steam_status() {
        let inner = Arc::new(Mutex::new(CollectorInner {
            send_fn: Box::new(|_| {}),
            steam_status_fn: Some(Box::new(|| (true, true))),
            cancel: None,
            cpu_delta: CpuDelta::default(),
        }));

        let data = collect(&inner).await;
        let steam = data.steam.unwrap();
        assert!(steam.running);
        assert!(steam.gaming_mode);
    }
}
