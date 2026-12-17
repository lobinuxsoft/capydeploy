//! Platform-independent parsing and assembly, shared by the local collector
//! and the Hub's SSH collector (which reads the same files remotely as text).

use capydeploy_protocol::telemetry::{
    BatteryMetrics, CpuMetrics, FanMetrics, GpuMetrics, MemoryMetrics, PowerMetrics, SteamStatus,
    TelemetryData,
};

/// Raw values of one sample. Negative means "not available".
#[derive(Debug, Clone)]
pub struct Reading {
    pub cpu_times: (u64, u64),
    pub cpu_temp: f64,
    pub cpu_freq: f64,
    pub gpu_usage: f64,
    pub gpu_temp: f64,
    pub gpu_freq: f64,
    pub gpu_mem_freq: f64,
    pub vram: (i64, i64),
    pub mem: (i64, i64, i64, i64),
    pub battery: (i32, String),
    pub power: (f64, f64),
    pub fan_rpm: i32,
}

impl Default for Reading {
    fn default() -> Self {
        Self {
            cpu_times: (0, 0),
            cpu_temp: -1.0,
            cpu_freq: -1.0,
            gpu_usage: -1.0,
            gpu_temp: -1.0,
            gpu_freq: -1.0,
            gpu_mem_freq: -1.0,
            vram: (-1, -1),
            mem: (-1, -1, -1, -1),
            battery: (-1, String::new()),
            power: (-1.0, -1.0),
            fan_rpm: -1,
        }
    }
}

/// CPU usage needs the previous sample's jiffies.
#[derive(Debug, Default, Clone, Copy)]
pub struct CpuDelta {
    prev_idle: u64,
    prev_total: u64,
    primed: bool,
}

/// Idle and total jiffies from the first line of `/proc/stat`.
pub fn cpu_times(stat: &str) -> (u64, u64) {
    let Some(line) = stat.lines().next().filter(|l| l.starts_with("cpu ")) else {
        return (0, 0);
    };
    let fields: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|f| f.parse().ok())
        .collect();
    match fields.get(3) {
        Some(idle) if fields.len() >= 4 => {
            (*idle, fields.iter().fold(0u64, |a, v| a.saturating_add(*v)))
        }
        _ => (0, 0),
    }
}

/// Active clock of a `pp_dpm_sclk`/`pp_dpm_mclk` listing (`*` line, else the last).
pub fn dpm_freq(text: &str) -> Option<f64> {
    let mut last = None;
    for line in text.lines() {
        let Some(freq) = line
            .split_whitespace()
            .nth(1)
            .map(|f| f.trim_end_matches("Mhz").trim_end_matches("MHz"))
            .and_then(|f| f.parse::<f64>().ok())
        else {
            continue;
        };
        if line.contains('*') {
            return Some(freq);
        }
        last = Some(freq);
    }
    last
}

/// (total, available, swap_total, swap_free) in bytes from `/proc/meminfo`.
pub fn mem_info(text: &str) -> (i64, i64, i64, i64) {
    let (mut total, mut avail, mut swap_total, mut swap_free) = (-1, -1, 0, 0);
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let Some(kb) = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<i64>().ok())
        else {
            continue;
        };
        let bytes = kb.saturating_mul(1024);
        match key {
            "MemTotal" => total = bytes,
            "MemAvailable" => avail = bytes,
            "SwapTotal" => swap_total = bytes,
            "SwapFree" => swap_free = bytes,
            _ => {}
        }
    }
    (total, avail, swap_total, swap_free)
}

/// Builds the protocol message from one reading, advancing the CPU delta.
pub fn assemble(
    r: &Reading,
    cpu_delta: &mut CpuDelta,
    steam: Option<SteamStatus>,
    timestamp: i64,
) -> TelemetryData {
    let (idle, total) = r.cpu_times;
    let cpu_usage = if cpu_delta.primed && total > cpu_delta.prev_total {
        let d_total = total - cpu_delta.prev_total;
        let d_idle = idle.saturating_sub(cpu_delta.prev_idle);
        let pct = (1.0 - d_idle as f64 / d_total as f64) * 100.0;
        (pct * 10.0).floor() / 10.0 // The Agent's rounding, kept as-is.
    } else {
        -1.0
    };
    *cpu_delta = CpuDelta {
        prev_idle: idle,
        prev_total: total,
        primed: true,
    };

    let cpu = (cpu_usage >= 0.0 || r.cpu_temp >= 0.0 || r.cpu_freq >= 0.0).then_some(CpuMetrics {
        usage_percent: cpu_usage,
        temp_celsius: r.cpu_temp,
        freq_m_hz: r.cpu_freq,
    });

    let gpu =
        (r.gpu_usage >= 0.0 || r.gpu_temp >= 0.0 || r.gpu_freq >= 0.0).then_some(GpuMetrics {
            usage_percent: r.gpu_usage,
            temp_celsius: r.gpu_temp,
            freq_m_hz: r.gpu_freq,
            mem_freq_m_hz: r.gpu_mem_freq.max(0.0),
            vram_used_bytes: r.vram.0.max(0),
            vram_total_bytes: r.vram.1.max(0),
        });

    let (mem_total, mem_avail, swap_total, swap_free) = r.mem;
    let memory = (mem_total > 0).then(|| MemoryMetrics {
        total_bytes: mem_total,
        available_bytes: mem_avail,
        usage_percent: ((mem_total - mem_avail) as f64 / mem_total as f64 * 100.0 * 10.0).floor()
            / 10.0,
        swap_total_bytes: swap_total.max(0),
        swap_free_bytes: swap_free.max(0),
    });

    let battery = (r.battery.0 >= 0).then(|| BatteryMetrics {
        capacity: r.battery.0,
        status: r.battery.1.clone(),
    });

    let (tdp, draw) = r.power;
    let power = (tdp > 0.0 || draw > 0.0).then_some(PowerMetrics {
        tdp_watts: tdp,
        power_watts: draw,
    });

    let fan = (r.fan_rpm >= 0).then_some(FanMetrics { rpm: r.fan_rpm });

    TelemetryData {
        timestamp,
        cpu,
        gpu,
        memory,
        battery,
        power,
        fan,
        steam,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpm_prefers_the_active_line() {
        assert_eq!(
            dpm_freq("0: 400Mhz\n1: 1000Mhz *\n2: 2500Mhz\n"),
            Some(1000.0)
        );
        assert_eq!(dpm_freq("0: 400Mhz\n2: 2500Mhz\n"), Some(2500.0));
        assert_eq!(dpm_freq("garbage"), None);
    }

    #[test]
    fn cpu_usage_needs_two_samples() {
        let mut delta = CpuDelta::default();
        let mut r = Reading {
            cpu_times: cpu_times("cpu  0 0 0 100 0\n"),
            ..Reading::default()
        };
        assert_eq!(
            assemble(&r, &mut delta, None, 0)
                .cpu
                .map(|c| c.usage_percent),
            None
        );
        r.cpu_times = cpu_times("cpu  50 0 0 150 0\n");
        assert_eq!(
            assemble(&r, &mut delta, None, 0)
                .cpu
                .map(|c| c.usage_percent),
            Some(50.0)
        );
    }
}
