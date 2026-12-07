mod control;
mod policy;

use crate::control::{compute_target_watts, request, Actuator};
use crate::policy::{Engine, Policy};
use clap::{Parser, ValueEnum};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

const COMPUTE_HINTS: [&str; 37] = [
    "gcc", "g++", "cc1", "cc1plus", "clang", "rustc", "cargo", "cmake", "ninja", "make", "ld",
    "lld", "mold", "go", "javac", "gradle", "mvn", "vite", "webpack", "esbuild", "tsc", "python",
    "python3", "pytest", "ffmpeg", "blender", "handbrake", "wine", "proton", "gamescope", "obs",
    "kdenlive", "magick", "v8", "ollama", "llama", "bun",
];

#[derive(Clone, Copy, ValueEnum)]
enum HoldOnAc {
    None,
    Ac,
    Bat,
}

#[derive(Clone, Copy, ValueEnum)]
enum FlowModeArg {
    Adaptive,
    Silent,
    Focus,
}

impl FlowModeArg {
    fn as_str(self) -> &'static str {
        match self {
            Self::Adaptive => "adaptive",
            Self::Silent => "silent",
            Self::Focus => "focus",
        }
    }
}

#[derive(Parser)]
#[command(about = "Measured task-aware demand sampling; --auto delegates verified changes to existing owner.")]
struct Args {
    /// NDJSON samples; no hardware access
    #[arg(long)]
    replay: Option<PathBuf>,

    /// JSON policy thresholds; no executable rules
    #[arg(long)]
    config: Option<PathBuf>,

    /// Apply verified recommendations through the existing power owner
    #[arg(long)]
    auto: bool,

    /// Preserve an existing manual hold until explicitly resumed or power change
    #[arg(long)]
    hold: bool,

    /// Scope preserved hold to AC or Battery
    #[arg(long, value_enum, default_value_t = HoldOnAc::None)]
    hold_on_ac: HoldOnAc,

    /// Flow operating mode
    #[arg(long, value_enum, default_value_t = FlowModeArg::Adaptive)]
    mode: FlowModeArg,

    /// Continuous monitoring until interrupted
    #[arg(long)]
    continuous: bool,

    #[arg(long, default_value_t = 3)]
    samples: usize,

    #[arg(long, default_value_t = 5.0)]
    interval: f64,
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn pressure(resource: &str) -> Option<f64> {
    let raw = read_trimmed(&PathBuf::from("/proc/pressure").join(resource))?;
    for line in raw.lines() {
        let mut fields = line.split_whitespace();
        if fields.next() == Some("some") {
            for field in fields {
                if let Some(val) = field.strip_prefix("avg10=") {
                    if let Ok(parsed) = val.parse::<f64>() {
                        return Some(parsed);
                    }
                }
            }
        }
    }
    None
}

type CpuCounters = HashMap<String, (u64, u64, u64)>;

fn cpu_counters() -> CpuCounters {
    let mut out = HashMap::new();
    let Ok(raw) = fs::read_to_string("/proc/stat") else {
        return out;
    };
    for line in raw.lines() {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else {
            continue;
        };
        if !name.starts_with("cpu") {
            continue;
        }
        let vals: Vec<u64> = parts
            .take(8)
            .filter_map(|p| p.parse::<u64>().ok())
            .collect();
        if vals.len() >= 4 {
            let total: u64 = vals.iter().sum();
            let idle = vals[3];
            let iowait = vals.get(4).copied().unwrap_or(0);
            out.insert(name.to_string(), (total, idle, iowait));
        }
    }
    out
}

type ProcMap = HashMap<(String, u64), (u64, i64, String)>;

fn scan_tasks(prev_procs: &ProcMap) -> (ProcMap, f64, String) {
    let mut current = HashMap::new();
    let mut total_dticks: u64 = 0;
    let mut nice_dticks: u64 = 0;
    let mut fg_by_comm: HashMap<String, u64> = HashMap::new();

    let Ok(entries) = fs::read_dir("/proc") else {
        return (current, 0.0, String::new());
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let Ok(raw) = fs::read_to_string(format!("/proc/{name}/stat")) else {
            continue;
        };
        let Some(lpar) = raw.find('(') else {
            continue;
        };
        let Some(rpar) = raw.rfind(')') else {
            continue;
        };
        if rpar <= lpar || raw.len() <= rpar + 2 {
            continue;
        }
        let comm = raw[lpar + 1..rpar].to_string();
        let rest: Vec<&str> = raw[rpar + 2..].split_whitespace().collect();
        if rest.len() < 20 {
            continue;
        }
        let Ok(utime) = rest[11].parse::<u64>() else {
            continue;
        };
        let Ok(stime) = rest[12].parse::<u64>() else {
            continue;
        };
        let Ok(nice) = rest[16].parse::<i64>() else {
            continue;
        };
        let Ok(starttime) = rest[19].parse::<u64>() else {
            continue;
        };
        let ticks = utime.saturating_add(stime);
        let key = (name, starttime);
        if let Some((prev_ticks, _, _)) = prev_procs.get(&key)
            && ticks > *prev_ticks
        {
            let dticks = ticks - *prev_ticks;
            total_dticks += dticks;
            if nice >= 10 {
                nice_dticks += dticks;
            } else {
                *fg_by_comm.entry(comm.clone()).or_insert(0) += dticks;
            }
        }
        current.insert(key, (ticks, nice, comm));
    }

    let nice_share = if total_dticks > 0 {
        ((nice_dticks as f64 / total_dticks as f64) * 1000.0).round() / 1000.0
    } else {
        0.0
    };
    let top_comm = fg_by_comm
        .into_iter()
        .max_by_key(|(_, dt)| *dt)
        .map(|(c, _)| c)
        .unwrap_or_default();

    (current, nice_share, top_comm)
}

#[allow(clippy::too_many_arguments)]
pub fn classify_task(
    cpu: Option<f64>,
    busiest_core: Option<f64>,
    busy_cores: usize,
    gpu: Option<f64>,
    io_pressure: Option<f64>,
    iowait: f64,
    nice_share: f64,
    top_comm: &str,
) -> &'static str {
    let cpu_v = cpu.unwrap_or(0.0);
    if nice_share >= 0.65 && cpu_v < 65.0 {
        return "background";
    }
    if io_pressure.unwrap_or(0.0) >= 10.0 && cpu_v < 25.0 && iowait >= 10.0 {
        return "io_bound";
    }
    if gpu.unwrap_or(0.0) >= 50.0 && cpu_v < 40.0 {
        return "gpu_compute";
    }
    let low = top_comm.to_ascii_lowercase();
    let is_compute = COMPUTE_HINTS.iter().any(|h| low.contains(h));
    if busy_cores >= 4 || cpu_v >= 55.0 {
        return if is_compute {
            "heavy_compile"
        } else {
            "heavy_compute"
        };
    }
    if busy_cores >= 2 || cpu_v >= 30.0 || busiest_core.unwrap_or(0.0) >= 80.0 {
        return if is_compute {
            "compile_burst"
        } else {
            "active_compute"
        };
    }
    if cpu_v >= 13.0 || busiest_core.unwrap_or(0.0) >= 35.0 || gpu.unwrap_or(0.0) >= 18.0 {
        return "interactive";
    }
    "idle"
}

fn read_temperatures() -> Option<f64> {
    let known = ["k10temp", "zenpower", "coretemp", "cpu_thermal", "soc_thermal"];
    let mut temps: Vec<f64> = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        for hw in entries.flatten() {
            let p = hw.path();
            if let Some(name) = read_trimmed(&p.join("name"))
                && known.contains(&name.as_str())
                && let Ok(files) = fs::read_dir(&p)
            {
                for f in files.flatten() {
                    let fname = f.file_name().to_string_lossy().into_owned();
                    if fname.starts_with("temp") && fname.ends_with("_input")
                        && let Some(raw) = read_trimmed(&f.path())
                        && let Ok(v) = raw.parse::<f64>()
                    {
                        temps.push(v / 1000.0);
                    }
                }
            }
        }
    }
    if temps.is_empty()
        && let Ok(zones) = fs::read_dir("/sys/class/thermal")
    {
        for z in zones.flatten() {
            let p = z.path();
            if let Some(zt) = read_trimmed(&p.join("type")) {
                let low = zt.to_ascii_lowercase();
                if (low.contains("x86_pkg_temp") || low.contains("cpu") || low.contains("acpitz"))
                    && let Some(raw) = read_trimmed(&p.join("temp"))
                    && let Ok(v) = raw.parse::<f64>()
                {
                    temps.push(v / 1000.0);
                }
            }
        }
    }
    temps.into_iter().reduce(f64::max)
}

fn read_gpu_busy() -> Option<f64> {
    let mut vals = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("card")
                && let Some(raw) = read_trimmed(&e.path().join("device/gpu_busy_percent"))
                && let Ok(v) = raw.parse::<f64>()
            {
                vals.push(v);
            }
        }
    }
    vals.into_iter().reduce(f64::max)
}

fn read_battery_and_ac() -> (Option<f64>, bool) {
    let mut bats = Vec::new();
    let mut ac_online = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
        for e in entries.flatten() {
            let p = e.path();
            let ptype = read_trimmed(&p.join("type")).unwrap_or_default();
            if ptype == "Mains" {
                if let Some(on) = read_trimmed(&p.join("online")) {
                    ac_online.push(on == "1");
                }
            } else if ptype == "Battery" {
                if read_trimmed(&p.join("scope")).as_deref() == Some("Device") {
                    continue;
                }
                if let Some(cap) = read_trimmed(&p.join("capacity"))
                    && let Ok(v) = cap.parse::<f64>()
                {
                    bats.push(v);
                }
            }
        }
    }
    if bats.is_empty()
        && let Ok(entries) = fs::read_dir("/sys/class/power_supply")
    {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("BAT")
                && let Some(cap) = read_trimmed(&e.path().join("capacity"))
                && let Ok(v) = cap.parse::<f64>()
            {
                bats.push(v);
            }
        }
    }
    let on_ac = if ac_online.is_empty() {
        true
    } else {
        ac_online.into_iter().any(|x| x)
    };
    (bats.into_iter().reduce(f64::min), on_ac)
}

fn sample(
    previous: &CpuCounters,
    previous_procs: &ProcMap,
    mode: &str,
    start: Instant,
) -> (CpuCounters, ProcMap, Value) {
    let counters = cpu_counters();
    let mut usage: HashMap<String, f64> = HashMap::new();
    let mut iowait_pct = 0.0_f64;

    for (key, &(total, idle_only, iowait)) in &counters {
        if let Some(&(prev_total, prev_idle, prev_iowait)) = previous.get(key)
            && total > prev_total
        {
            let delta = (total - prev_total) as f64;
            let idle_total = (idle_only + iowait) as f64;
            let prev_idle_total = (prev_idle + prev_iowait) as f64;
            let pct = (100.0 * (delta - (idle_total - prev_idle_total)) / delta).clamp(0.0, 100.0);
            usage.insert(key.clone(), pct);
            if key == "cpu" {
                iowait_pct =
                    (100.0 * (iowait.saturating_sub(prev_iowait) as f64) / delta).clamp(0.0, 100.0);
            }
        }
    }

    let (procs, nice_share, top_comm) = scan_tasks(previous_procs);
    let (battery, fallback_ac) = read_battery_and_ac();

    let status = request("STATUS").unwrap_or_else(|_| {
        let ppd = Actuator::read_profile().unwrap_or_else(|_| "balanced".into());
        let tier = match ppd.as_str() {
            "power-saver" => "quiet",
            "performance" => "extreme",
            _ => "standard",
        };
        json!({
            "status": "ok",
            "tier": tier,
            "profile": ppd,
            "on_ac": fallback_ac,
            "backend": "powerprofilesctl"
        })
    });

    let core_vals: Vec<f64> = usage
        .iter()
        .filter(|(k, _)| k.as_str() != "cpu")
        .map(|(_, &v)| v)
        .collect();
    let cpu = usage.get("cpu").copied();
    let busiest_core = core_vals.iter().copied().reduce(f64::max);
    let busy_cores = core_vals.iter().filter(|&&v| v >= 60.0).count();
    let gpu = read_gpu_busy();
    let io_p = pressure("io");
    let cpu_p = pressure("cpu");
    let mem_p = pressure("memory");
    let temp = read_temperatures();
    let task_class = classify_task(cpu, busiest_core, busy_cores, gpu, io_p, iowait_pct, nice_share, &top_comm);
    let tier = status.get("tier").and_then(|v| v.as_str()).unwrap_or("standard");
    let profile = status.get("profile").and_then(|v| v.as_str()).unwrap_or("balanced");
    let on_ac = status.get("on_ac").and_then(|v| v.as_bool()).unwrap_or(fallback_ac);
    let target_watts = status
        .get("target_w")
        .and_then(|v| v.as_i64())
        .unwrap_or_else(|| compute_target_watts(tier, profile, on_ac));

    let measured = json!({
        "time": start.elapsed().as_secs_f64(),
        "cpu": cpu,
        "busiest_core": busiest_core,
        "busy_cores": busy_cores,
        "gpu": gpu,
        "temperature": temp,
        "battery": battery,
        "memory_pressure": mem_p,
        "cpu_pressure": cpu_p,
        "io_pressure": io_p,
        "iowait": (iowait_pct * 100.0).round() / 100.0,
        "nice_share": nice_share,
        "top_comm": top_comm,
        "task_class": task_class,
        "mode": mode,
        "on_ac": on_ac,
        "tier": tier,
        "profile": profile,
        "target_watts": target_watts,
    });

    (counters, procs, measured)
}

fn main() -> ExitCode {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let args = Args::parse();
    let policy: Policy = if let Some(ref cfg_path) = args.config {
        match fs::read_to_string(cfg_path).and_then(|s| Ok(serde_json::from_str::<Policy>(&s)?)) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("Error loading policy config: {e}");
                return ExitCode::from(2);
            }
        }
    } else {
        Policy::default()
    };

    let mut engine = match Engine::new(policy, args.mode.as_str()) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Policy error: {e}");
            return ExitCode::from(2);
        }
    };

    if args.auto && (!args.continuous || args.replay.is_some()) {
        eprintln!("--auto requires live continuous mode");
        return ExitCode::from(2);
    }

    match args.hold_on_ac {
        HoldOnAc::Ac => {
            engine.override_active = true;
            engine.hold_on_ac = Some(true);
        }
        HoldOnAc::Bat => {
            engine.override_active = true;
            engine.hold_on_ac = Some(false);
        }
        HoldOnAc::None if args.hold => {
            engine.override_active = true;
            engine.hold_on_ac = None;
        }
        HoldOnAc::None => {}
    }

    let mut actuator = if args.auto { Some(Actuator::new()) } else { None };
    let stdout = std::io::stdout();

    if let Some(ref replay_path) = args.replay {
        let Ok(file) = fs::File::open(replay_path) else {
            eprintln!("Unable to open replay file {}", replay_path.display());
            return ExitCode::from(1);
        };
        let reader = std::io::BufReader::new(file);
        for line in reader.lines().map_while(Result::ok) {
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(&line).map_err(|e| e.to_string()).and_then(|v| engine.update(&v)) {
                Ok(dec) => println!("{dec}"),
                Err(e) => {
                    eprintln!("Replay error: {e}");
                    return ExitCode::from(1);
                }
            }
        }
        return ExitCode::SUCCESS;
    }

    let max_interval = 60.0_f64.min(engine.policy.maximum_gap);
    if !(1.0..=max_interval).contains(&args.interval) {
        eprintln!("Interval must be 1..60s within policy maximum_gap");
        return ExitCode::from(2);
    }

    let start = Instant::now();
    if args.continuous {
        let mut counters = cpu_counters();
        let (mut procs, _, _) = scan_tasks(&HashMap::new());
        loop {
            std::thread::sleep(Duration::from_secs_f64(args.interval));
            let (next_c, next_p, measured) = sample(&counters, &procs, args.mode.as_str(), start);
            counters = next_c;
            procs = next_p;
            let out_line = match engine.update(&measured) {
                Ok(dec) => {
                    let final_dec = if let Some(ref mut act) = actuator {
                        let now_t = measured["time"].as_f64().unwrap_or(0.0);
                        act.apply(&mut engine, dec.clone(), now_t).unwrap_or(dec)
                    } else {
                        dec
                    };
                    json!({ "sample": measured, "decision": final_dec })
                }
                Err(_) => json!({ "error": "Telemetry unavailable; automatic changes suspended" }),
            };
            let mut lock = stdout.lock();
            let _ = writeln!(lock, "{out_line}");
            let _ = lock.flush();
        }
    }

    if !(1..=120).contains(&args.samples) {
        eprintln!("Use 1..120 samples, interval 1..60s within policy maximum_gap");
        return ExitCode::from(2);
    }

    let mut counters = cpu_counters();
    let (mut procs, _, _) = scan_tasks(&HashMap::new());
    for _ in 0..args.samples {
        std::thread::sleep(Duration::from_secs_f64(args.interval));
        let (next_c, next_p, measured) = sample(&counters, &procs, args.mode.as_str(), start);
        counters = next_c;
        procs = next_p;
        if let Ok(dec) = engine.update(&measured) {
            let mut lock = stdout.lock();
            let _ = writeln!(lock, "{}", json!({ "sample": measured, "decision": dec }));
            let _ = lock.flush();
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_escalation_and_thermal_guard() {
        let mut engine = Engine::new(Policy::default(), "adaptive").unwrap();
        let s1 = json!({
            "time": 1.0,
            "cpu": 5.0,
            "busiest_core": 10.0,
            "busy_cores": 0,
            "temperature": 45.0,
            "battery": 80.0,
            "on_ac": true,
            "tier": "quiet",
            "profile": "power-saver"
        });
        let d1 = engine.update(&s1).unwrap();
        assert_eq!(d1["schema"], 1);
        assert_eq!(d1["recommended"]["tier"], "quiet");

        // Sustained heavy compute over 10s (in advisory mode, current stays at quiet/power-saver)
        let mut d_last = d1;
        for t in 2..=12 {
            let s = json!({
                "time": t as f64,
                "cpu": 85.0,
                "busiest_core": 98.0,
                "busy_cores": 8,
                "temperature": 72.0,
                "battery": 80.0,
                "on_ac": true,
                "tier": "quiet",
                "profile": "power-saver"
            });
            d_last = engine.update(&s).unwrap();
        }
        assert_eq!(d_last["recommended"]["tier"], "extreme");
        assert_eq!(d_last["recommended"]["profile"], "performance");

        // Thermal emergency >= 96C forces immediate quiet/power-saver
        let hot = json!({
            "time": 13.0,
            "cpu": 90.0,
            "busiest_core": 100.0,
            "busy_cores": 8,
            "temperature": 97.0,
            "battery": 80.0,
            "on_ac": true,
            "tier": "quiet",
            "profile": "power-saver"
        });
        let d_hot = engine.update(&hot).unwrap();
        assert_eq!(d_hot["recommended"]["tier"], "quiet");
        assert_eq!(d_hot["recommended"]["profile"], "power-saver");
    }

    #[test]
    fn classify_task_categories() {
        assert_eq!(classify_task(Some(20.0), Some(30.0), 0, None, None, 0.0, 0.8, "pacman"), "background");
        assert_eq!(classify_task(Some(60.0), Some(90.0), 4, None, None, 0.0, 0.0, "rustc"), "heavy_compile");
        assert_eq!(classify_task(Some(5.0), Some(8.0), 0, None, None, 0.0, 0.0, ""), "idle");
    }
}
