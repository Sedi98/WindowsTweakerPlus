//! Live CPU / GPU / power readings from Windows performance counters.
//!
//! One long-lived hidden PowerShell process samples the counters once a second and prints a JSON
//! line per sample; a reader thread keeps the newest one. Values the machine does not expose
//! (e.g. RAPL power on non-Intel hardware) stay `None`.
use serde::Deserialize;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

const SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$paths = @(
  '\Processor Information(_Total)\% Processor Utility',
  '\Processor Information(*)\Actual Frequency',
  '\Processor Information(_Total)\Processor Frequency',
  '\Processor Information(_Total)\% Processor Performance',
  '\Energy Meter(RAPL_Package0_PKG)\Power',
  '\Energy Meter(RAPL_Package0_PP1)\Power',
  '\GPU Engine(*engtype_3D)\Utilization Percentage',
  '\PhysicalDisk(_Total)\Disk Bytes/sec',
  '\PhysicalDisk(_Total)\% Idle Time',
  '\Network Interface(*)\Bytes Received/sec',
  '\Network Interface(*)\Bytes Sent/sec')
while ($true) {
  $o = [ordered]@{}; $freqs = @(); $gpu = 0.0; $seenGpu = $false; $rx = 0.0; $tx = 0.0; $seenNet = $false
  foreach ($s in (Get-Counter -Counter $paths).CounterSamples) {
    $p = $s.Path
    if ($p -like '*% processor utility') { $o.load = $s.CookedValue }
    elseif ($p -like '*% processor performance') { $o.perf = $s.CookedValue }
    elseif ($p -like '*\processor frequency') { $o.pf = $s.CookedValue }
    elseif ($p -like '*\actual frequency') { if ($p -notlike '*(_total)*') { $freqs += $s.CookedValue } }
    elseif ($p -like '*rapl_package0_pkg)*') { $o.pkg = $s.CookedValue }
    elseif ($p -like '*rapl_package0_pp1)*') { $o.gt = $s.CookedValue }
    elseif ($p -like '*physicaldisk*disk bytes/sec') { $o.disk = $s.CookedValue }
    elseif ($p -like '*physicaldisk*% idle time') { $o.idle = $s.CookedValue }
    elseif ($p -like '*network interface*' -and $p -notmatch 'loopback|isatap|teredo|pseudo') {
      $seenNet = $true
      if ($p -like '*bytes received/sec') { $rx += $s.CookedValue } else { $tx += $s.CookedValue }
    }
    elseif ($p -like '*gpu engine*') { $gpu += $s.CookedValue; $seenGpu = $true }
  }
  if ($freqs.Count -gt 0) { $o.mhz = ($freqs | Measure-Object -Average).Average }
  elseif ($o.pf -and $o.perf) { $o.mhz = $o.pf * $o.perf / 100 }
  if ($seenGpu) { $o.gpu = $gpu }
  if ($seenNet) { $o.rx = $rx; $o.tx = $tx }
  [Console]::Out.WriteLine(($o | ConvertTo-Json -Compress))
  [Console]::Out.Flush()
}
"#;

#[derive(Debug, Clone, Default, Deserialize)]
struct Raw {
    load: Option<f64>,
    mhz: Option<f64>,
    pkg: Option<f64>,
    gt: Option<f64>,
    gpu: Option<f64>,
    disk: Option<f64>,
    idle: Option<f64>,
    rx: Option<f64>,
    tx: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct Latest {
    pub cpu_load: Option<f32>,
    pub cpu_ghz: Option<f32>,
    pub cpu_watts: Option<f32>,
    pub gpu_load: Option<f32>,
    pub gpu_watts: Option<f32>,
    /// Disk throughput and busy time, network receive / send, in bytes per second.
    pub disk_bps: Option<f32>,
    pub disk_active: Option<f32>,
    pub net_rx: Option<f32>,
    pub net_tx: Option<f32>,
    /// Increments with every sample so the UI can tell a fresh reading from a stale one.
    pub seq: u64,
}

pub struct Sampler {
    latest: Arc<Mutex<Latest>>,
    child: Option<Child>,
}

impl Sampler {
    pub fn start() -> Self {
        let latest = Arc::new(Mutex::new(Latest::default()));
        // A script file (not stdin) so the endless loop is parsed as one unit.
        let script = std::env::temp_dir().join(format!("wtp_monitor_{}.ps1", std::process::id()));
        if std::fs::write(&script, SCRIPT).is_err() {
            return Self {
                latest,
                child: None,
            };
        }
        let spawned = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&script)
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = spawned else {
            return Self {
                latest,
                child: None,
            };
        };
        if let Some(stdout) = child.stdout.take() {
            let sink = latest.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    let Ok(raw) = serde_json::from_str::<Raw>(&line) else {
                        continue;
                    };
                    let mut l = sink.lock().unwrap_or_else(|e| e.into_inner());
                    l.cpu_load = raw.load.map(|v| v.clamp(0.0, 100.0) as f32);
                    l.cpu_ghz = raw.mhz.map(|v| (v / 1000.0) as f32);
                    // Energy Meter counters report milliwatts.
                    l.cpu_watts = raw.pkg.map(|v| (v / 1000.0) as f32);
                    l.gpu_watts = raw.gt.map(|v| (v / 1000.0) as f32);
                    l.gpu_load = raw.gpu.map(|v| v.clamp(0.0, 100.0) as f32);
                    l.disk_bps = raw.disk.map(|v| v.max(0.0) as f32);
                    l.disk_active = raw.idle.map(|v| (100.0 - v).clamp(0.0, 100.0) as f32);
                    l.net_rx = raw.rx.map(|v| v.max(0.0) as f32);
                    l.net_tx = raw.tx.map(|v| v.max(0.0) as f32);
                    l.seq += 1;
                }
            });
        }
        Self {
            latest,
            child: Some(child),
        }
    }

    pub fn latest(&self) -> Latest {
        self.latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_file(
            std::env::temp_dir().join(format!("wtp_monitor_{}.ps1", std::process::id())),
        );
    }
}
