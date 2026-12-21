//! Rate limiting for download progress events.
//!
//! A fast connection delivers a chunk every few milliseconds. Sending one UI
//! event per chunk (or per 256 KiB) floods the webview: the progress bar's
//! CSS transition restarts on every update and barely moves, and the app
//! restarts before it catches up. [`ProgressThrottle`] lets through at most
//! one update per interval, plus the first and the last one.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Default gap between two progress events sent to the UI.
pub const DEFAULT_INTERVAL: Duration = Duration::from_millis(100);

/// Decides which `(downloaded, total)` updates are worth sending.
#[derive(Debug)]
pub struct ProgressThrottle {
    interval: Duration,
    last_sent: Mutex<Option<Instant>>,
}

impl ProgressThrottle {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last_sent: Mutex::new(None),
        }
    }

    /// Returns true if this update should be sent, using the current time.
    pub fn should_send(&self, downloaded: u64, total: Option<u64>) -> bool {
        self.should_send_at(downloaded, total, Instant::now())
    }

    /// Same as [`Self::should_send`] with an explicit clock, for tests.
    pub fn should_send_at(&self, downloaded: u64, total: Option<u64>, now: Instant) -> bool {
        let mut last = self.last_sent.lock().unwrap_or_else(|e| e.into_inner());
        let finished = total.is_some_and(|t| downloaded >= t);
        let due = match *last {
            None => true,
            Some(prev) => now.saturating_duration_since(prev) >= self.interval,
        };
        if finished || due {
            *last = Some(now);
            true
        } else {
            false
        }
    }
}

impl Default for ProgressThrottle {
    fn default() -> Self {
        Self::new(DEFAULT_INTERVAL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn first_update_is_always_sent() {
        let t = ProgressThrottle::default();
        assert!(t.should_send_at(0, Some(1_000), Instant::now()));
    }

    #[test]
    fn updates_inside_the_interval_are_dropped() {
        let t = ProgressThrottle::new(100 * MS);
        let start = Instant::now();
        assert!(t.should_send_at(0, Some(1_000), start));
        assert!(!t.should_send_at(10, Some(1_000), start + 5 * MS));
        assert!(!t.should_send_at(20, Some(1_000), start + 99 * MS));
        assert!(t.should_send_at(30, Some(1_000), start + 100 * MS));
        assert!(!t.should_send_at(40, Some(1_000), start + 150 * MS));
        assert!(t.should_send_at(50, Some(1_000), start + 200 * MS));
    }

    #[test]
    fn final_update_is_always_sent() {
        let t = ProgressThrottle::new(100 * MS);
        let start = Instant::now();
        assert!(t.should_send_at(0, Some(1_000), start));
        assert!(t.should_send_at(1_000, Some(1_000), start + MS));
    }

    #[test]
    fn unknown_total_still_sends_every_interval() {
        let t = ProgressThrottle::new(100 * MS);
        let start = Instant::now();
        assert!(t.should_send_at(0, None, start));
        assert!(!t.should_send_at(500, None, start + 50 * MS));
        assert!(t.should_send_at(900, None, start + 120 * MS));
    }

    /// A 94 MB AppImage in ~1 s, chunk every ~2 ms: about one event per
    /// 100 ms instead of hundreds, and the last one reports 100 %.
    #[test]
    fn fast_download_sends_few_events_and_ends_at_total() {
        let t = ProgressThrottle::new(100 * MS);
        let start = Instant::now();
        let total = 94_000_000u64;
        let chunk = 200_000u64;
        let mut sent = Vec::new();
        let mut downloaded = 0;
        let mut i = 0u32;
        loop {
            if t.should_send_at(downloaded, Some(total), start + 2 * i * MS) {
                sent.push(downloaded);
            }
            if downloaded == total {
                break;
            }
            downloaded = (downloaded + chunk).min(total);
            i += 1;
        }
        assert!(sent.len() <= 12, "sent {} events", sent.len());
        assert_eq!(sent.last(), Some(&total));
    }
}
