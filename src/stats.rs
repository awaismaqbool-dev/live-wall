use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Instant;

const HISTORY: usize = 900;
const CLK_TCK: f64 = 100.0;

#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub cpu: f32,
    pub ram_mb: f32,
    pub gpu: f32,
}

pub struct Sampler {
    last_jiffies: Option<u64>,
    last_rc6_ms: Option<u64>,
    last_at: Option<Instant>,
    intel_gt: Option<PathBuf>,
    pub cpu: f32,
    pub ram_mb: f32,
    pub ram_pct: f32,
    pub gpu: f32,
    pub gpu_mhz: u32,
    pub cpu_peak: f32,
    pub ram_peak: f32,
    pub gpu_peak: f32,
    pub cores: u32,
    pub ram_total_gb: f32,
    pub gpu_name: String,
    pub history: VecDeque<Sample>,
}

impl Sampler {
    pub fn new() -> Self {
        let intel_gt = find_intel_gt();
        Self {
            last_jiffies: proc_jiffies(),
            last_rc6_ms: intel_gt.as_ref().and_then(|p| read_u64(&p.join("rc6_residency_ms"))),
            last_at: Some(Instant::now()),
            gpu_name: gpu_name(intel_gt.as_deref()),
            intel_gt,
            cpu: 0.0,
            ram_mb: rss_mb(),
            ram_pct: 0.0,
            gpu: 0.0,
            gpu_mhz: 0,
            cpu_peak: 0.0,
            ram_peak: 0.0,
            gpu_peak: 0.0,
            cores: std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(1),
            ram_total_gb: mem_total_kb() as f32 / 1_048_576.0,
            history: VecDeque::with_capacity(HISTORY),
        }
    }

    pub fn sample(&mut self) {
        let now = Instant::now();
        let ram_mb = rss_mb();
        let ram_total_kb = mem_total_kb().max(1) as f32;
        self.ram_mb = ram_mb;
        self.ram_pct = (ram_mb * 1024.0) / ram_total_kb * 100.0;

        if let (Some(prev), Some(at), Some(curr)) =
            (self.last_jiffies, self.last_at, proc_jiffies())
        {
            let elapsed = now.saturating_duration_since(at).as_secs_f64().max(0.05);
            let delta = curr.saturating_sub(prev) as f64;
            self.cpu = ((delta / CLK_TCK) / elapsed * 100.0).clamp(0.0, 400.0) as f32;
        }
        self.last_jiffies = proc_jiffies();

        if let Some(gt) = &self.intel_gt {
            self.gpu_mhz = read_u64(&gt.join("rps_act_freq_mhz")).unwrap_or(0) as u32;
            let rc6 = read_u64(&gt.join("rc6_residency_ms"));
            if let (Some(prev_rc6), Some(at), Some(curr_rc6)) =
                (self.last_rc6_ms, self.last_at, rc6)
            {
                let elapsed_ms = now.saturating_duration_since(at).as_millis() as f64;
                if elapsed_ms > 50.0 {
                    let idle = curr_rc6.saturating_sub(prev_rc6) as f64;
                    let busy = (1.0 - (idle / elapsed_ms)).clamp(0.0, 1.0);
                    self.gpu = (busy * 100.0) as f32;
                }
            } else {
                let min = read_u64(&gt.join("rps_min_freq_mhz")).unwrap_or(0) as f32;
                let max = read_u64(&gt.join("rps_max_freq_mhz")).unwrap_or(0) as f32;
                if max > min {
                    self.gpu = ((self.gpu_mhz as f32 - min) / (max - min) * 100.0).clamp(0.0, 100.0);
                }
            }
            self.last_rc6_ms = rc6;
        }
        self.last_at = Some(now);

        self.cpu_peak = self.cpu_peak.max(self.cpu);
        self.ram_peak = self.ram_peak.max(self.ram_mb);
        self.gpu_peak = self.gpu_peak.max(self.gpu);

        self.history.push_back(Sample {
            cpu: self.cpu,
            ram_mb: self.ram_mb,
            gpu: self.gpu,
        });
        while self.history.len() > HISTORY {
            self.history.pop_front();
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "cpu": self.cpu,
            "cpu_label": format!("{:.0}%", self.cpu),
            "cpu_peak": self.cpu_peak,
            "ram_mb": self.ram_mb,
            "ram_label": format!("{:.0} MB", self.ram_mb),
            "ram_pct": self.ram_pct,
            "ram_peak": self.ram_peak,
            "gpu": self.gpu,
            "gpu_label": format!("{:.0}% GPU", self.gpu),
            "gpu_peak": self.gpu_peak,
            "gpu_mhz": self.gpu_mhz,
            "gpu_name": self.gpu_name,
            "cores": self.cores,
            "ram_total_gb": self.ram_total_gb,
            "history_cpu": self.history.iter().map(|s| s.cpu).collect::<Vec<_>>(),
            "history_ram": self.history.iter().map(|s| s.ram_mb).collect::<Vec<_>>(),
            "history_gpu": self.history.iter().map(|s| s.gpu).collect::<Vec<_>>(),
        })
    }
}

fn rss_mb() -> f32 {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
        return 0.0;
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb: f32 = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0.0);
            return kb / 1024.0;
        }
    }
    0.0
}

fn mem_total_kb() -> u64 {
    let Ok(info) = std::fs::read_to_string("/proc/meminfo") else {
        return 1;
    };
    for line in info.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(1);
        }
    }
    1
}

fn proc_jiffies() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let rest = stat.rsplit(')').next()?;
    let parts: Vec<&str> = rest.split_whitespace().collect();
    let utime: u64 = parts.get(11)?.parse().ok()?;
    let stime: u64 = parts.get(12)?.parse().ok()?;
    Some(utime + stime)
}

fn find_intel_gt() -> Option<PathBuf> {
    let entries = std::fs::read_dir("/sys/class/drm").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let vendor = std::fs::read_to_string(entry.path().join("device/vendor")).ok()?;
        if !vendor.trim().eq_ignore_ascii_case("0x8086") {
            continue;
        }
        let gt = entry.path().join("gt/gt0");
        if gt.join("rc6_residency_ms").is_file() || gt.join("rps_act_freq_mhz").is_file() {
            return Some(gt);
        }
    }
    None
}

fn gpu_name(gt: Option<&Path>) -> String {
    let Some(gt) = gt else {
        return "GPU".into();
    };
    let device = gt
        .parent()
        .and_then(|p| p.parent())
        .map(|card| card.join("device/device"))
        .and_then(|p| std::fs::read_to_string(p).ok());
    match device.as_deref().map(str::trim) {
        Some("0x591b") | Some("0x5916") | Some("0x5912") => "Intel HD 630".into(),
        Some(_) => "Intel GPU".into(),
        None => "Intel GPU".into(),
    }
}

fn read_u64(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path)
        .ok()?
        .trim()
        .parse()
        .ok()
}
