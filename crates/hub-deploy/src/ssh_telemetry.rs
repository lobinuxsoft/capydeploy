//! Telemetry from an SSH device: one long-lived exec dumps the same `/proc`
//! and `/sys` files the Agent reads, and the shared parser turns them into
//! `TelemetryData`.

use capydeploy_hub_ssh::SshSession;
use capydeploy_protocol::telemetry::{SteamStatus, TelemetryData};
use capydeploy_telemetry::parse::{self, CpuDelta, Reading};
use tokio_util::sync::CancellationToken;

use crate::DeployError;
use crate::ssh::ssh_err;

/// Seconds between samples, same default as the Agent.
pub const TELEMETRY_INTERVAL: u32 = 2;

/// Path discovery mirrors `sysfs_linux::resolve_paths`; the loop prints one
/// `KEY value` line per metric and `END` per sample.
const SCRIPT: &str = r#"for d in /sys/class/hwmon/*; do
  n=$(cat "$d/name" 2>/dev/null)
  case "$n" in k10temp|coretemp)
    [ -z "$ct" ] && [ -e "$d/temp1_input" ] && ct="$d/temp1_input"
    [ -z "$pc" ] && [ -e "$d/power1_cap" ] && pc="$d/power1_cap"
    if [ -z "$pa" ]; then
      if [ -e "$d/power1_average" ]; then pa="$d/power1_average"; elif [ -e "$d/power1_input" ]; then pa="$d/power1_input"; fi
    fi;;
  esac
  [ -z "$fan" ] && [ -e "$d/fan1_input" ] && fan="$d/fan1_input"
done
for c in /sys/class/drm/card? /sys/class/drm/card??; do
  v="$c/device"; [ -e "$v/gpu_busy_percent" ] || continue
  gb="$v/gpu_busy_percent"
  for h in "$v"/hwmon/*/temp1_input; do [ -e "$h" ] && gt="$h" && break; done
  gf="$v/pp_dpm_sclk"; gm="$v/pp_dpm_mclk"; vu="$v/mem_info_vram_used"; vt="$v/mem_info_vram_total"
  break
done
for b in /sys/class/power_supply/BAT*; do [ -e "$b" ] && bat="$b" && break; done
r() { [ -n "$2" ] && v=$(cat "$2" 2>/dev/null) && echo "$1 $v"; }
p() { [ -n "$2" ] && v=$(grep -m1 '\*' "$2" 2>/dev/null) && echo "$1 $v"; }
while :; do
  echo "STAT $(head -n1 /proc/stat)"
  grep -E '^(MemTotal|MemAvailable|SwapTotal|SwapFree):' /proc/meminfo | sed 's/^/MEM /'
  echo "CF $(cat /sys/devices/system/cpu/cpu[0-9]*/cpufreq/scaling_cur_freq 2>/dev/null | tr '\n' ' ')"
  r CT "$ct"; r GB "$gb"; r GT "$gt"; p GF "$gf"; p GM "$gm"; r VU "$vu"; r VT "$vt"
  r PC "$pc"; r PA "$pa"; r FAN "$fan"
  [ -n "$bat" ] && r BC "$bat/capacity" && r BS "$bat/status"
  pgrep -x steam >/dev/null && echo "STEAM 1"
  pgrep -x 'gamescope|gamescope-wl' >/dev/null && echo "GS 1"
  echo END
  sleep "$1"
done"#;

/// Streams samples until `cancel` fires or the session drops.
pub async fn stream_telemetry(
    session: &SshSession,
    cancel: &CancellationToken,
    mut send: impl FnMut(TelemetryData),
) -> Result<(), DeployError> {
    let command = format!(
        "sh -c {} sh {TELEMETRY_INTERVAL}",
        capydeploy_hub_ssh::sh_quote(SCRIPT)
    );
    let mut sample = Sample::default();
    let mut cpu_delta = CpuDelta::default();
    session
        .exec_lines(&command, cancel, |line| {
            if line == "END" {
                send(std::mem::take(&mut sample).finish(&mut cpu_delta));
            } else {
                sample.push(line);
            }
        })
        .await
        .map_err(ssh_err)
}

/// Lines of one sample; every value is hostile text and parses or is dropped.
#[derive(Default)]
struct Sample {
    reading: Reading,
    meminfo: String,
    steam: bool,
    gaming_mode: bool,
}

impl Sample {
    fn push(&mut self, line: &str) {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        let r = &mut self.reading;
        match key {
            "STAT" => r.cpu_times = parse::cpu_times(value),
            "MEM" => {
                self.meminfo.push_str(value);
                self.meminfo.push('\n');
            }
            "CF" => r.cpu_freq = avg_mhz(value),
            "CT" => r.cpu_temp = milli(value),
            "GB" => r.gpu_usage = num(value).unwrap_or(-1.0),
            "GT" => r.gpu_temp = milli(value),
            "GF" => r.gpu_freq = parse::dpm_freq(value).unwrap_or(-1.0),
            "GM" => r.gpu_mem_freq = parse::dpm_freq(value).unwrap_or(-1.0),
            "VU" => r.vram.0 = int(value).unwrap_or(-1),
            "VT" => r.vram.1 = int(value).unwrap_or(-1),
            "PC" => r.power.0 = micro(value),
            "PA" => r.power.1 = micro(value),
            "FAN" => r.fan_rpm = int(value).and_then(|v| i32::try_from(v).ok()).unwrap_or(-1),
            "BC" => r.battery.0 = int(value).and_then(|v| i32::try_from(v).ok()).unwrap_or(-1),
            "BS" => r.battery.1 = value.chars().take(32).collect(),
            "STEAM" => self.steam = true,
            "GS" => self.gaming_mode = true,
            _ => {}
        }
    }

    fn finish(mut self, cpu_delta: &mut CpuDelta) -> TelemetryData {
        self.reading.mem = parse::mem_info(&self.meminfo);
        if self.reading.battery.0 >= 0 && self.reading.battery.1.is_empty() {
            self.reading.battery.1 = "Unknown".into();
        }
        let steam = Some(SteamStatus {
            running: self.steam,
            gaming_mode: self.gaming_mode,
        });
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
            .unwrap_or(0);
        parse::assemble(&self.reading, cpu_delta, steam, now)
    }
}

fn int(v: &str) -> Option<i64> {
    v.trim().parse().ok()
}

fn num(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok().filter(|f| f.is_finite())
}

fn milli(v: &str) -> f64 {
    num(v).map_or(-1.0, |n| n / 1000.0)
}

fn micro(v: &str) -> f64 {
    num(v).map_or(-1.0, |n| n / 1_000_000.0)
}

/// Mean of per-core kHz values, in MHz (truncated, like the Agent).
fn avg_mhz(v: &str) -> f64 {
    let khz: Vec<u64> = v
        .split_whitespace()
        .filter_map(|f| f.parse().ok())
        .collect();
    match u64::try_from(khz.len()) {
        Ok(n) if n > 0 => (khz.iter().fold(0u64, |a, k| a.saturating_add(*k)) / n / 1000) as f64,
        _ => -1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_parses() {
        let mut s = Sample::default();
        for l in [
            "STAT cpu  10 0 10 80 0",
            "MEM MemTotal:  1000 kB",
            "MEM MemAvailable:  250 kB",
            "CF 1000000 3000000 ",
            "CT 55000",
            "GF 1: 1600Mhz *",
            "BC 87",
            "FAN junk",
        ] {
            s.push(l);
        }
        let d = s.finish(&mut CpuDelta::default());
        let cpu = d.cpu.unwrap();
        assert_eq!((cpu.temp_celsius, cpu.freq_m_hz), (55.0, 2000.0));
        assert_eq!(d.gpu.unwrap().freq_m_hz, 1600.0);
        assert_eq!(d.memory.unwrap().usage_percent, 75.0);
        assert_eq!(d.battery.unwrap().status, "Unknown");
        assert!(d.fan.is_none());
    }
}
