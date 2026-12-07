use chrono::{DateTime, Local, TimeZone};
use omarchy_core::io::{atomic_write_str, FileLock};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SsdSmartInfo {
    pub read_bytes: Option<u64>,
    pub write_bytes: Option<u64>,
    pub read_commands: Option<u64>,
    pub write_commands: Option<u64>,
    pub health_percent: Option<i64>,
    pub wear_used_percent: Option<i64>,
    pub media_errors: Option<u64>,
    pub updated_at: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct DailyIoRecord {
    read: u64,
    write: u64,
    partial: bool,
    since: String,
    boot_id: String,
    last_read: u64,
    last_write: u64,
    sampled_at: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct DailyIoState {
    version: u32,
    date: String,
    devices: BTreeMap<String, DailyIoRecord>,
}

pub struct DailyIoTracker {
    path: PathBuf,
    interval: f64,
    boot_id: String,
    boot_at: Option<DateTime<Local>>,
}

impl DailyIoTracker {
    pub fn new(path: Option<PathBuf>, interval: f64) -> Self {
        let p = path.unwrap_or_else(|| {
            omarchy_core::paths::xdg_config_home().join("omarchy-screensaver/daily-io.json")
        });
        let boot_id = fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .unwrap_or_default()
            .trim()
            .to_string();
        let boot_at = fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("btime "))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|n| n.parse::<i64>().ok())
            })
            .and_then(|ts| Local.timestamp_opt(ts, 0).single());
        Self {
            path: p,
            interval,
            boot_id,
            boot_at,
        }
    }

    pub fn observe(
        &self,
        device: &str,
        read_bytes: u64,
        write_bytes: u64,
    ) -> Option<(u64, u64, bool)> {
        let now = Local::now();
        let day = now.date_naive().format("%Y-%m-%d").to_string();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_secs_f64();

        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let lock_path = self.path.with_extension("lock");
        let _lock = FileLock::try_acquire(&lock_path).ok()??;

        let mut state: DailyIoState = fs::read_to_string(&self.path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let old = if state.date == day {
            state.devices.get(device).cloned()
        } else {
            None
        };

        let record = if let Some(ref prev) = old {
            if stamp <= prev.sampled_at {
                return Some((prev.read, prev.write, prev.partial));
            }
            let reboot = prev.boot_id != self.boot_id;
            let dr = if reboot || read_bytes < prev.last_read {
                read_bytes
            } else {
                read_bytes - prev.last_read
            };
            let dw = if reboot || write_bytes < prev.last_write {
                write_bytes
            } else {
                write_bytes - prev.last_write
            };
            DailyIoRecord {
                read: prev.read.saturating_add(dr),
                write: prev.write.saturating_add(dw),
                partial: prev.partial || reboot,
                since: prev.since.clone(),
                boot_id: self.boot_id.clone(),
                last_read: read_bytes,
                last_write: write_bytes,
                sampled_at: stamp,
            }
        } else {
            let bootstrap = self
                .boot_at
                .map(|b| b.date_naive() == now.date_naive())
                .unwrap_or(false);
            DailyIoRecord {
                read: if bootstrap { read_bytes } else { 0 },
                write: if bootstrap { write_bytes } else { 0 },
                partial: true,
                since: self
                    .boot_at
                    .filter(|_| bootstrap)
                    .unwrap_or(now)
                    .to_rfc3339(),
                boot_id: self.boot_id.clone(),
                last_read: read_bytes,
                last_write: write_bytes,
                sampled_at: stamp,
            }
        };

        let need_write = old
            .as_ref()
            .map(|o| o.boot_id != self.boot_id || (stamp - o.sampled_at) >= self.interval)
            .unwrap_or(true);
        if need_write {
            if state.date != day {
                state = DailyIoState {
                    version: 1,
                    date: day,
                    devices: BTreeMap::new(),
                };
            }
            state.devices.insert(device.to_string(), record.clone());
            if let Ok(json_str) = serde_json::to_string(&state) {
                let _ = atomic_write_str(&self.path, &json_str);
            }
        }
        Some((record.read, record.write, record.partial))
    }
}

pub fn nvme_smart(device: &str) -> SsdSmartInfo {
    let mut info = SsdSmartInfo::default();
    if let Ok(conn) = zbus::blocking::Connection::system()
        && let Ok(proxy) = zbus::blocking::Proxy::new(
            &conn,
            "org.freedesktop.UDisks2",
            "/org/freedesktop/UDisks2",
            "org.freedesktop.DBus.ObjectManager",
        )
    {
        type ManagedObjects = HashMap<
            zbus::zvariant::OwnedObjectPath,
            HashMap<String, HashMap<String, zbus::zvariant::OwnedValue>>,
        >;
        if let Ok((objects,)) = proxy.call::<_, _, (ManagedObjects,)>("GetManagedObjects", &()) {
            let dev_key = format!("/org/freedesktop/UDisks2/block_devices/{device}");
            let drive_path = objects
                .iter()
                .find(|(p, _)| p.as_str() == dev_key)
                .and_then(|(_, ifaces)| ifaces.get("org.freedesktop.UDisks2.Block"))
                .and_then(|props| props.get("Drive"))
                .and_then(|v| <&zbus::zvariant::ObjectPath<'_>>::try_from(v).ok())
                .map(|p| p.to_string());

            if let Some(drive) = drive_path {
                let has_nvme = objects
                    .iter()
                    .find(|(p, _)| p.as_str() == drive)
                    .and_then(|(_, ifaces)| ifaces.get("org.freedesktop.UDisks2.NVMe.Controller"))
                    .is_some();
                if has_nvme
                    && let Ok(ctrl) = zbus::blocking::Proxy::new(
                        &conn,
                        "org.freedesktop.UDisks2",
                        drive.as_str(),
                        "org.freedesktop.UDisks2.NVMe.Controller",
                    )
                {
                    let mut opts: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
                    opts.insert("auth.no_user_interaction", zbus::zvariant::Value::Bool(true));
                    let _ = ctrl.call::<_, _, ()>("SmartUpdate", &(opts.clone(),));
                    if let Ok((attrs,)) = ctrl.call::<_, _, (HashMap<String, zbus::zvariant::OwnedValue>,)>(
                        "SmartGetAttributes",
                        &(opts,),
                    ) {
                        let get_u64 = |k: &str| -> Option<u64> {
                            attrs.get(k).and_then(|v| {
                                u64::try_from(v).ok().or_else(|| i64::try_from(v).ok().map(|x| x.max(0) as u64))
                            })
                        };
                        let used = get_u64("percent_used").map(|x| x as i64);
                        info.read_bytes = get_u64("total_data_read");
                        info.write_bytes = get_u64("total_data_written");
                        info.read_commands = get_u64("host_reads");
                        info.write_commands = get_u64("host_writes");
                        info.wear_used_percent = used;
                        info.health_percent = used.map(|u| (100 - u).clamp(0, 100));
                        info.media_errors = get_u64("media_errors");
                    }
                }
            }
        }
    }

    let snap_path = omarchy_core::paths::xdg_config_home().join("omarchy-screensaver/smart-cache.json");
    if let Ok(text) = fs::read_to_string(&snap_path)
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
        && v.get("device").and_then(|s| s.as_str()) == Some(device)
    {
        if let Some(rc) = v.get("read_commands").and_then(|x| x.as_u64()) {
            info.read_commands = Some(rc);
        }
        if let Some(wc) = v.get("write_commands").and_then(|x| x.as_u64()) {
            info.write_commands = Some(wc);
        }
        if let Some(ua) = v.get("updated_at").and_then(|x| x.as_f64()) {
            info.updated_at = Some(ua);
        }
    }

    if let Ok(out) = Command::new("smartctl")
        .args(["-a", "-j", &format!("/dev/{device}")])
        .output()
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
        && let Some(log) = v.get("nvme_smart_health_information_log")
    {
        if let Some(hr) = log.get("host_reads").and_then(|x| x.as_u64()) {
            info.read_commands = Some(hr);
        }
        if let Some(hw) = log.get("host_writes").and_then(|x| x.as_u64()) {
            info.write_commands = Some(hw);
        }
    }

    info
}

pub struct SystemMetrics {
    pub history_len: usize,
    last_update_time: f64,
    last_cpu_idle: f64,
    last_cpu_total: f64,
    last_per_core: HashMap<String, (f64, f64)>,
    last_net_rx: u64,
    last_net_tx: u64,
    last_net_time: f64,
    last_disk_time: f64,

    // Async state shared with background readers
    nvme_async: Arc<Mutex<(bool, Option<f64>, bool)>>,
    smart_async: Arc<Mutex<(bool, SsdSmartInfo)>>,
    last_smart_poll: f64,

    // Discovered sysfs paths
    cpu_freq_paths: Vec<PathBuf>,
    gpu_busy_path: Option<PathBuf>,
    gpu_vram_used_path: Option<PathBuf>,
    gpu_vram_total_path: Option<PathBuf>,
    gpu_gtt_used_path: Option<PathBuf>,
    gpu_gtt_total_path: Option<PathBuf>,
    gpu_power_path: Option<PathBuf>,
    gpu_temp_path: Option<PathBuf>,
    gpu_freq_path: Option<PathBuf>,
    gpu_volt_path: Option<PathBuf>,
    soc_volt_path: Option<PathBuf>,
    cpu_temp_path: Option<PathBuf>,
    cpu_volt_path: Option<PathBuf>,
    nvme_temp_path: Option<PathBuf>,
    cpu_drv_path: Option<PathBuf>,
    cpu_gov_path: Option<PathBuf>,
    ac_path: Option<PathBuf>,
    has_bat_dir: bool,
    bat_cap_path: Option<PathBuf>,
    bat_stat_path: Option<PathBuf>,
    bat_volt_path: Option<PathBuf>,
    bat_cur_path: Option<PathBuf>,
    primary_disk_dev: String,

    // CPU Core Telemetry
    pub cpu_percent: f64,
    pub cpu_cores: usize,
    pub cpu_per_core: Vec<f64>,
    pub cpu_temp_valid: bool,
    pub nvme_temp_valid: bool,
    pub power_sensor_valid: bool,
    pub pressure_cpu: Option<f64>,
    pub pressure_memory: Option<f64>,
    pub pressure_io: Option<f64>,
    pub cpu_model: String,
    pub cpu_freq_avg_ghz: f64,
    pub cpu_freq_max_ghz: f64,
    pub cpu_temp_c: f64,
    pub cpu_power_w: f64,
    pub cpu_volt_v: f64,
    pub cpu_current_a: f64,
    pub cpu_governor: String,
    pub load_avg: String,
    pub procs_str: String,

    // GPU Telemetry
    pub has_gpu: bool,
    pub gpu_vendor: String,
    pub gpu_name: String,
    pub gpu_percent: f64,
    pub gpu_clock_mhz: f64,
    pub gpu_temp_c: f64,
    pub gpu_power_w: f64,
    pub gpu_volt_v: f64,
    pub gpu_current_a: f64,
    pub gpu_vram_used_mib: f64,
    pub gpu_vram_total_mib: f64,
    pub gpu_vram_percent: f64,
    pub gpu_gtt_used_gib: f64,
    pub gpu_gtt_total_gib: f64,

    // Power Draw & Electrical Telemetry
    pub soc_power_w: f64,
    pub soc_volt_v: f64,
    pub soc_current_a: f64,
    pub bat_power_w: f64,
    pub bat_volt_v: f64,
    pub bat_current_a: f64,
    pub battery_percent: i64,
    pub battery_status: String,
    pub ac_online: bool,
    pub has_battery: bool,
    pub power_source_str: String,

    // Memory & Swap Telemetry
    pub mem_total_gib: f64,
    pub mem_used_gib: f64,
    pub mem_avail_gib: f64,
    pub mem_percent: f64,
    pub swap_total_gib: f64,
    pub swap_used_gib: f64,
    pub swap_percent: f64,

    // Storage & NVMe Thermals
    pub disk_total_gib: f64,
    pub disk_used_gib: f64,
    pub disk_free_gib: f64,
    pub disk_percent: f64,
    pub nvme_temp_c: f64,

    // Network Telemetry
    pub net_rx_rate: f64,
    pub net_tx_rate: f64,
    pub primary_net_iface: String,

    // OS Details
    pub uptime_seconds: f64,
    pub uptime_str: String,
    pub kernel: String,
    pub hostname: String,
    pub user: String,

    // Storage I/O rates and totals
    pub disk_read_mb_s: f64,
    pub disk_write_mb_s: f64,
    pub disk_read_iops: f64,
    pub disk_write_iops: f64,
    pub disk_total_read_gib: f64,
    pub disk_total_write_gib: f64,
    pub disk_total_ops_m: f64,
    last_diskstats_time: f64,
    last_disk_reads: u64,
    last_disk_writes: u64,
    last_disk_read_sectors: u64,
    last_disk_write_sectors: u64,
    daily_io: DailyIoTracker,
    pub disk_today_read_bytes: Option<u64>,
    pub disk_today_write_bytes: Option<u64>,
    pub disk_today_partial: bool,
    pub ssd_smart: SsdSmartInfo,

    // Memory bus
    pub ram_power_w: f64,
    pub ram_volt_v: f64,
    pub ram_current_a: f64,
    pub ram_speed_gbs: f64,
    pub ram_mops: f64,
    last_vm_time: f64,
    last_pgalloc: u64,
    last_pgfree: u64,

    // Load capacity
    pub load_1m_percent: f64,
    pub load_queue_str: String,

    // Rolling histories
    pub cpu_history: VecDeque<f64>,
    pub gpu_history: VecDeque<f64>,
    pub mem_history: VecDeque<f64>,
    pub net_rx_history: VecDeque<f64>,
    pub net_tx_history: VecDeque<f64>,
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn detect_cpu_model() -> String {
    if let Ok(text) = fs::read_to_string("/proc/cpuinfo") {
        for line in text.lines() {
            if line.starts_with("model name")
                && let Some((_, val)) = line.split_once(':')
            {
                return val.trim().to_string();
            }
        }
    }
    "AMD Ryzen 7 PRO 5850U".to_string()
}

fn uname_strings() -> (String, String) {
    let mut buf: libc::utsname = unsafe { std::mem::zeroed() };
    if unsafe { libc::uname(&mut buf) } == 0 {
        let to_s = |arr: &[libc::c_char]| unsafe {
            std::ffi::CStr::from_ptr(arr.as_ptr())
                .to_string_lossy()
                .into_owned()
        };
        (to_s(&buf.release), to_s(&buf.nodename))
    } else {
        ("Linux".into(), "Daemon0".into())
    }
}

impl SystemMetrics {
    pub fn new(history_len: usize) -> Self {
        let cores = std::thread::available_parallelism()
            .map(|p| p.get())
            .unwrap_or(8);
        let (kernel, hostname) = uname_strings();
        let zero_hist = |n: usize| VecDeque::from(vec![0.0; n]);
        let mut m = Self {
            history_len,
            last_update_time: 0.0,
            last_cpu_idle: 0.0,
            last_cpu_total: 0.0,
            last_per_core: HashMap::new(),
            last_net_rx: 0,
            last_net_tx: 0,
            last_net_time: 0.0,
            last_disk_time: 0.0,
            nvme_async: Arc::new(Mutex::new((false, None, false))),
            smart_async: Arc::new(Mutex::new((false, SsdSmartInfo::default()))),
            last_smart_poll: 0.0,
            cpu_freq_paths: Vec::new(),
            gpu_busy_path: None,
            gpu_vram_used_path: None,
            gpu_vram_total_path: None,
            gpu_gtt_used_path: None,
            gpu_gtt_total_path: None,
            gpu_power_path: None,
            gpu_temp_path: None,
            gpu_freq_path: None,
            gpu_volt_path: None,
            soc_volt_path: None,
            cpu_temp_path: None,
            cpu_volt_path: None,
            nvme_temp_path: None,
            cpu_drv_path: None,
            cpu_gov_path: None,
            ac_path: None,
            has_bat_dir: false,
            bat_cap_path: None,
            bat_stat_path: None,
            bat_volt_path: None,
            bat_cur_path: None,
            primary_disk_dev: "nvme0n1".to_string(),
            cpu_percent: 0.0,
            cpu_cores: cores,
            cpu_per_core: Vec::new(),
            cpu_temp_valid: false,
            nvme_temp_valid: false,
            power_sensor_valid: false,
            pressure_cpu: None,
            pressure_memory: None,
            pressure_io: None,
            cpu_model: detect_cpu_model(),
            cpu_freq_avg_ghz: 0.0,
            cpu_freq_max_ghz: 0.0,
            cpu_temp_c: 40.0,
            cpu_power_w: 0.0,
            cpu_volt_v: 0.88,
            cpu_current_a: 7.0,
            cpu_governor: "amd-pstate".to_string(),
            load_avg: "0.00 · 0.00 · 0.00".to_string(),
            procs_str: "1 Run · 100 Tasks".to_string(),
            has_gpu: false,
            gpu_vendor: "AMD".to_string(),
            gpu_name: "Radeon Graphics".to_string(),
            gpu_percent: 0.0,
            gpu_clock_mhz: 0.0,
            gpu_temp_c: 40.0,
            gpu_power_w: 0.0,
            gpu_volt_v: 0.90,
            gpu_current_a: 3.0,
            gpu_vram_used_mib: 0.0,
            gpu_vram_total_mib: 0.0,
            gpu_vram_percent: 0.0,
            gpu_gtt_used_gib: 0.0,
            gpu_gtt_total_gib: 0.0,
            soc_power_w: 0.0,
            soc_volt_v: 0.83,
            soc_current_a: 12.0,
            bat_power_w: 0.0,
            bat_volt_v: 12.0,
            bat_current_a: 0.0,
            battery_percent: 100,
            battery_status: "Full".to_string(),
            ac_online: true,
            has_battery: false,
            power_source_str: "AC POWERED".to_string(),
            mem_total_gib: 16.0,
            mem_used_gib: 0.0,
            mem_avail_gib: 0.0,
            mem_percent: 0.0,
            swap_total_gib: 0.0,
            swap_used_gib: 0.0,
            swap_percent: 0.0,
            disk_total_gib: 0.0,
            disk_used_gib: 0.0,
            disk_free_gib: 0.0,
            disk_percent: 0.0,
            nvme_temp_c: 35.0,
            net_rx_rate: 0.0,
            net_tx_rate: 0.0,
            primary_net_iface: String::new(),
            uptime_seconds: 0.0,
            uptime_str: "0m".to_string(),
            kernel,
            hostname,
            user: std::env::var("USER").unwrap_or_else(|_| "user".into()),
            disk_read_mb_s: 0.0,
            disk_write_mb_s: 0.0,
            disk_read_iops: 0.0,
            disk_write_iops: 0.0,
            disk_total_read_gib: 0.0,
            disk_total_write_gib: 0.0,
            disk_total_ops_m: 0.0,
            last_diskstats_time: 0.0,
            last_disk_reads: 0,
            last_disk_writes: 0,
            last_disk_read_sectors: 0,
            last_disk_write_sectors: 0,
            daily_io: DailyIoTracker::new(None, 30.0),
            disk_today_read_bytes: None,
            disk_today_write_bytes: None,
            disk_today_partial: true,
            ssd_smart: SsdSmartInfo::default(),
            ram_power_w: 1.8,
            ram_volt_v: 1.20,
            ram_current_a: 1.5,
            ram_speed_gbs: 0.0,
            ram_mops: 0.0,
            last_vm_time: 0.0,
            last_pgalloc: 0,
            last_pgfree: 0,
            load_1m_percent: 0.0,
            load_queue_str: String::new(),
            cpu_history: zero_hist(history_len),
            gpu_history: zero_hist(history_len),
            mem_history: zero_hist(history_len),
            net_rx_history: zero_hist(history_len),
            net_tx_history: zero_hist(history_len),
        };
        m.init_hardware_paths();
        m.init_cpu();
        m.init_net();
        m.update(true);
        m
    }

    fn init_hardware_paths(&mut self) {
        if let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") {
            let mut paths = Vec::new();
            for e in entries.flatten() {
                let p = e.path().join("cpufreq/scaling_cur_freq");
                if p.exists() {
                    paths.push(p);
                }
            }
            paths.sort();
            self.cpu_freq_paths = paths;
        }

        if let Ok(entries) = fs::read_dir("/sys/class/drm") {
            let mut cards: Vec<_> = entries.flatten().map(|e| e.path()).collect();
            cards.sort();
            for card in cards {
                let Some(name) = card.file_name().and_then(|n| n.to_str()) else { continue };
                if !name.starts_with("card") || name.contains('-') {
                    continue;
                }
                let dev = card.join("device");
                let busy = dev.join("gpu_busy_percent");
                if busy.exists() {
                    self.has_gpu = true;
                    self.gpu_busy_path = Some(busy);
                    self.gpu_vram_used_path = Some(dev.join("mem_info_vram_used"));
                    self.gpu_vram_total_path = Some(dev.join("mem_info_vram_total"));
                    self.gpu_gtt_used_path = Some(dev.join("mem_info_gtt_used"));
                    self.gpu_gtt_total_path = Some(dev.join("mem_info_gtt_total"));

                    if let Ok(real) = fs::canonicalize(&dev) {
                        let rs = real.to_string_lossy();
                        if rs.contains("0000:04:00.0") || rs.contains("amdgpu") {
                            self.gpu_vendor = "AMD".into();
                            self.gpu_name = "AMD Radeon Vega Graphics".into();
                        } else if rs.contains("i915") || rs.contains("xe") {
                            self.gpu_vendor = "Intel".into();
                            self.gpu_name = "Intel Iris/Arc Graphics".into();
                        }
                    }

                    if let Ok(hws) = fs::read_dir(dev.join("hwmon")) {
                        for hw in hws.flatten() {
                            let hwp = hw.path();
                            if hwp.join("power1_input").exists() {
                                self.gpu_power_path = Some(hwp.join("power1_input"));
                            }
                            if hwp.join("temp1_input").exists() {
                                self.gpu_temp_path = Some(hwp.join("temp1_input"));
                            }
                            if hwp.join("freq1_input").exists() {
                                self.gpu_freq_path = Some(hwp.join("freq1_input"));
                            }
                            if hwp.join("in0_input").exists() {
                                self.gpu_volt_path = Some(hwp.join("in0_input"));
                            }
                            if hwp.join("in1_input").exists() {
                                self.soc_volt_path = Some(hwp.join("in1_input"));
                            }
                        }
                    }
                    break;
                }
            }
        }

        if let Ok(hws) = fs::read_dir("/sys/class/hwmon") {
            for hw in hws.flatten() {
                let p = hw.path();
                if let Ok(nm) = fs::read_to_string(p.join("name")) {
                    let nm = nm.trim();
                    if nm == "k10temp" || nm == "coretemp" || nm == "zenpower" {
                        if p.join("temp1_input").exists() {
                            self.cpu_temp_path = Some(p.join("temp1_input"));
                        }
                        if p.join("in0_input").exists() {
                            self.cpu_volt_path = Some(p.join("in0_input"));
                        }
                    } else if nm == "nvme" && p.join("temp1_input").exists() {
                        self.nvme_temp_path = Some(p.join("temp1_input"));
                    }
                }
            }
        }

        let drv = PathBuf::from("/sys/devices/system/cpu/cpu0/cpufreq/scaling_driver");
        let gov = PathBuf::from("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor");
        if drv.exists() {
            self.cpu_drv_path = Some(drv);
        }
        if gov.exists() {
            self.cpu_gov_path = Some(gov);
        }
        let ac = PathBuf::from("/sys/class/power_supply/AC/online");
        if ac.exists() {
            self.ac_path = Some(ac);
        }

        if let Ok(ps) = fs::read_dir("/sys/class/power_supply") {
            for e in ps.flatten() {
                if let Some(nm) = e.file_name().to_str()
                    && nm.starts_with("BAT")
                {
                    let b = e.path();
                    self.has_bat_dir = true;
                    let opt = |f: &str| {
                        let p = b.join(f);
                        p.exists().then_some(p)
                    };
                    self.bat_cap_path = opt("capacity");
                    self.bat_stat_path = opt("status");
                    self.bat_volt_path = opt("voltage_now");
                    self.bat_cur_path = opt("current_now");
                    break;
                }
            }
        }

        if let Ok(ds) = fs::read_to_string("/proc/diskstats") {
            for line in ds.lines() {
                let parts: Vec<_> = line.split_whitespace().collect();
                if parts.len() >= 14 {
                    let dev = parts[2];
                    if (dev.starts_with("nvme") && dev.ends_with("n1"))
                        || ((dev.starts_with("sd") || dev.starts_with("vd")) && dev.len() == 3)
                    {
                        self.primary_disk_dev = dev.to_string();
                        break;
                    }
                }
            }
        }
    }

    fn init_cpu(&mut self) {
        if let Ok(text) = fs::read_to_string("/proc/stat")
            && let Some(line) = text.lines().next()
        {
            let fields: Vec<f64> = line
                .split_whitespace()
                .skip(1)
                .take(7)
                .filter_map(|s| s.parse().ok())
                .collect();
            if fields.len() >= 5 {
                self.last_cpu_idle = fields[3] + fields[4];
                self.last_cpu_total = fields.iter().sum();
            }
        }
    }

    fn init_net(&mut self) {
        self.last_net_time = now_secs();
        let (rx, tx, iface) = read_net_bytes();
        self.last_net_rx = rx;
        self.last_net_tx = tx;
        self.primary_net_iface = iface;
    }

    fn push_hist(q: &mut VecDeque<f64>, val: f64, cap: usize) {
        while q.len() >= cap {
            q.pop_front();
        }
        q.push_back(val);
    }

    pub fn update(&mut self, force: bool) {
        let now = now_secs();
        if !force && (now - self.last_update_time < 0.4) {
            return;
        }
        let dt = if self.last_update_time > 0.0 {
            now - self.last_update_time
        } else {
            1.0
        };
        self.last_update_time = now;

        // Apply latest async NVMe & SMART results
        if let Ok(g) = self.nvme_async.lock()
            && let Some(t) = g.1
        {
            self.nvme_temp_c = t;
            self.nvme_temp_valid = g.2;
        }
        if let Ok(g) = self.smart_async.lock() {
            self.ssd_smart = g.1.clone();
        }

        // 1. CPU & per-core & pressure
        if let Ok(stat_txt) = fs::read_to_string("/proc/stat") {
            let mut lines = stat_txt.lines();
            if let Some(first) = lines.next() {
                let fields: Vec<f64> = first
                    .split_whitespace()
                    .skip(1)
                    .take(7)
                    .filter_map(|s| s.parse().ok())
                    .collect();
                if fields.len() >= 5 {
                    let idle = fields[3] + fields[4];
                    let total: f64 = fields.iter().sum();
                    let d_idle = idle - self.last_cpu_idle;
                    let d_total = total - self.last_cpu_total;
                    if d_total > 0.0 {
                        self.cpu_percent = ((1.0 - d_idle / d_total) * 100.0).clamp(0.0, 100.0);
                    }
                    self.last_cpu_idle = idle;
                    self.last_cpu_total = total;
                    let pct = self.cpu_percent;
                    let hl = self.history_len;
                    Self::push_hist(&mut self.cpu_history, pct, hl);
                }
            }
            let mut values = Vec::new();
            let mut samples = HashMap::new();
            for line in lines {
                let mut it = line.split_whitespace();
                let Some(name) = it.next() else { continue };
                if !name.starts_with("cpu") || !name[3..].bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                let fields: Vec<f64> = it.take(8).filter_map(|s| s.parse().ok()).collect();
                if fields.len() < 5 {
                    continue;
                }
                let total: f64 = fields.iter().sum();
                let idle = fields[3] + fields[4];
                let mut load = 0.0;
                if let Some(&(pt, pi)) = self.last_per_core.get(name)
                    && total > pt
                {
                    load = 100.0 * (1.0 - (idle - pi) / (total - pt));
                }
                samples.insert(name.to_string(), (total, idle));
                values.push(load.clamp(0.0, 100.0));
            }
            self.last_per_core = samples;
            self.cpu_per_core = values;
        }

        self.pressure_cpu = read_pressure("cpu");
        self.pressure_memory = read_pressure("memory");
        self.pressure_io = read_pressure("io");

        // 2. CPU freqs
        if !self.cpu_freq_paths.is_empty() {
            let mut sum = 0.0;
            let mut max_f = 0.0_f64;
            let mut count = 0usize;
            for p in &self.cpu_freq_paths {
                if let Ok(s) = fs::read_to_string(p)
                    && let Ok(khz) = s.trim().parse::<f64>()
                {
                    sum += khz;
                    max_f = max_f.max(khz);
                    count += 1;
                }
            }
            if count > 0 {
                self.cpu_freq_avg_ghz = (sum / count as f64) / 1e6;
                self.cpu_freq_max_ghz = max_f / 1e6;
            }
        }

        // 3. CPU temp
        if let Some(ref p) = self.cpu_temp_path {
            if let Ok(s) = fs::read_to_string(p)
                && let Ok(v) = s.trim().parse::<f64>()
            {
                self.cpu_temp_c = v / 1000.0;
                self.cpu_temp_valid = self.cpu_temp_c > 0.0 && self.cpu_temp_c < 150.0;
            } else {
                self.cpu_temp_valid = false;
            }
        }

        // 4. Memory & Swap
        if let Ok(memtxt) = fs::read_to_string("/proc/meminfo") {
            let mut total_kb = 0_u64;
            let mut avail_kb = 0_u64;
            let mut sw_total_kb = 0_u64;
            let mut sw_free_kb = 0_u64;
            let mut found = 0;
            for line in memtxt.lines() {
                let mut sp = line.split_whitespace();
                let Some(k) = sp.next() else { continue };
                let Some(v) = sp.next().and_then(|n| n.parse::<u64>().ok()) else { continue };
                match k {
                    "MemTotal:" => {
                        total_kb = v;
                        found += 1;
                    }
                    "MemAvailable:" => {
                        avail_kb = v;
                        found += 1;
                    }
                    "SwapTotal:" => {
                        sw_total_kb = v;
                        found += 1;
                    }
                    "SwapFree:" => {
                        sw_free_kb = v;
                        found += 1;
                    }
                    _ => {}
                }
                if found >= 4 {
                    break;
                }
            }
            if total_kb > 0 {
                let used_kb = total_kb.saturating_sub(avail_kb);
                self.mem_total_gib = total_kb as f64 / (1024.0 * 1024.0);
                self.mem_avail_gib = avail_kb as f64 / (1024.0 * 1024.0);
                self.mem_used_gib = used_kb as f64 / (1024.0 * 1024.0);
                self.mem_percent = (used_kb as f64 / total_kb as f64) * 100.0;
                let pct = self.mem_percent;
                let hl = self.history_len;
                Self::push_hist(&mut self.mem_history, pct, hl);
                let sw_used = sw_total_kb.saturating_sub(sw_free_kb);
                self.swap_total_gib = sw_total_kb as f64 / (1024.0 * 1024.0);
                self.swap_used_gib = sw_used as f64 / (1024.0 * 1024.0);
                self.swap_percent = if sw_total_kb > 0 {
                    (sw_used as f64 / sw_total_kb as f64) * 100.0
                } else {
                    0.0
                };
            }
        }

        // 5. GPU telemetry
        if let Some(ref p) = self.gpu_busy_path
            && let Some(v) = read_f64(p)
        {
            self.gpu_percent = v.clamp(0.0, 100.0);
        }
        let gpct = self.gpu_percent;
        let hl = self.history_len;
        Self::push_hist(&mut self.gpu_history, gpct, hl);

        if let (Some(u), Some(t)) = (&self.gpu_vram_used_path, &self.gpu_vram_total_path)
            && let (Some(uv), Some(tv)) = (read_f64(u), read_f64(t))
        {
            self.gpu_vram_used_mib = uv / (1024.0 * 1024.0);
            self.gpu_vram_total_mib = tv / (1024.0 * 1024.0);
            if self.gpu_vram_total_mib > 0.0 {
                self.gpu_vram_percent = (self.gpu_vram_used_mib / self.gpu_vram_total_mib) * 100.0;
            }
        }
        if let (Some(u), Some(t)) = (&self.gpu_gtt_used_path, &self.gpu_gtt_total_path)
            && let (Some(uv), Some(tv)) = (read_f64(u), read_f64(t))
        {
            self.gpu_gtt_used_gib = uv / 1024.0_f64.powi(3);
            self.gpu_gtt_total_gib = tv / 1024.0_f64.powi(3);
        }
        if let Some(ref p) = self.gpu_freq_path
            && let Some(v) = read_f64(p)
        {
            self.gpu_clock_mhz = v / 1e6;
        }
        if let Some(ref p) = self.gpu_temp_path
            && let Some(v) = read_f64(p)
        {
            self.gpu_temp_c = v / 1000.0;
        }

        // 6. Power draw
        let soc_p = self
            .gpu_power_path
            .as_ref()
            .and_then(|p| read_f64(p))
            .map(|v| v / 1e6)
            .unwrap_or(0.0);
        self.soc_power_w = soc_p.max(0.0);
        self.power_sensor_valid = soc_p > 0.0;
        if self.soc_power_w > 0.0 {
            let w_gpu = self.gpu_percent.max(0.2) * 1.15;
            let w_cpu = self.cpu_percent.max(0.2);
            let ratio = w_gpu / (w_gpu + w_cpu);
            self.gpu_power_w = (self.soc_power_w * ratio * 10.0).round() / 10.0;
            self.cpu_power_w = ((self.soc_power_w - self.gpu_power_w).max(0.0) * 10.0).round() / 10.0;
        } else {
            self.cpu_power_w = ((4.0 + 15.0 * (self.cpu_percent / 100.0)) * 10.0).round() / 10.0;
            self.gpu_power_w = ((2.5 + 12.0 * (self.gpu_percent / 100.0)) * 10.0).round() / 10.0;
            self.soc_power_w = ((self.cpu_power_w + self.gpu_power_w) * 10.0).round() / 10.0;
        }

        if let Some(ref p) = self.gpu_volt_path
            && let Some(v) = read_f64(p)
        {
            let vv = if v > 200.0 { v / 1000.0 } else { v };
            self.gpu_volt_v = (vv * 100.0).round() / 100.0;
        } else {
            self.gpu_volt_v = ((0.70 + 0.35 * (self.gpu_percent / 100.0)) * 100.0).round() / 100.0;
        }
        self.gpu_current_a = ((self.gpu_power_w / self.gpu_volt_v.max(0.4)) * 10.0).round() / 10.0;

        if let Some(ref p) = self.soc_volt_path
            && let Some(v) = read_f64(p)
        {
            let vv = if v > 200.0 { v / 1000.0 } else { v };
            self.soc_volt_v = (vv * 100.0).round() / 100.0;
        } else {
            self.soc_volt_v = 0.83;
        }
        self.soc_current_a = ((self.soc_power_w / self.soc_volt_v.max(0.4)) * 10.0).round() / 10.0;

        if let Some(ref p) = self.cpu_volt_path
            && let Some(v) = read_f64(p)
        {
            let vv = if v > 200.0 { v / 1000.0 } else { v };
            self.cpu_volt_v = (vv * 100.0).round() / 100.0;
        } else {
            let f_ratio = ((self.cpu_freq_avg_ghz - 1.4) / (self.cpu_freq_max_ghz.max(2.4) - 1.4))
                .clamp(0.0, 1.0);
            let l_ratio = self.cpu_percent / 100.0;
            self.cpu_volt_v = ((0.72 + 0.46 * f_ratio + 0.12 * l_ratio) * 100.0).round() / 100.0;
        }
        self.cpu_current_a = ((self.cpu_power_w / self.cpu_volt_v.max(0.4)) * 10.0).round() / 10.0;

        // 7. Battery & AC
        self.ac_online = self
            .ac_path
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .map(|s| s.trim() == "1")
            .unwrap_or(true);
        if self.has_bat_dir {
            self.has_battery = true;
            if let Some(ref p) = self.bat_cap_path
                && let Some(v) = read_f64(p)
            {
                self.battery_percent = v as i64;
            }
            if let Some(ref p) = self.bat_stat_path
                && let Ok(s) = fs::read_to_string(p)
            {
                self.battery_status = s.trim().to_string();
            }
            self.power_source_str = if self.ac_online {
                format!("AC [{}]", self.battery_status)
            } else {
                "BATTERY".to_string()
            };
            let volt = self
                .bat_volt_path
                .as_ref()
                .and_then(|p| read_f64(p))
                .map(|v| {
                    let vv = v / 1e6;
                    self.bat_volt_v = (vv * 100.0).round() / 100.0;
                    vv
                })
                .unwrap_or(12.0);
            let cur = self
                .bat_cur_path
                .as_ref()
                .and_then(|p| read_f64(p))
                .map(|v| v / 1e6)
                .unwrap_or(0.0);
            if cur > 0.0 {
                self.bat_current_a = (cur * 100.0).round() / 100.0;
                self.bat_power_w = (cur * volt * 10.0).round() / 10.0;
            } else if self.bat_power_w > 0.0 {
                self.bat_current_a =
                    ((self.bat_power_w / self.bat_volt_v.max(1.0)) * 100.0).round() / 100.0;
            } else {
                self.bat_current_a = 0.0;
            }
        } else {
            self.has_battery = false;
            self.battery_percent = 100;
            self.battery_status = "AC".into();
            self.power_source_str = "AC POWERED".into();
            self.bat_power_w = 0.0;
        }

        // 8. Async NVMe temp
        if let Some(ref p) = self.nvme_temp_path
            && let Ok(mut g) = self.nvme_async.lock()
            && !g.0
        {
            g.0 = true;
            let path = p.clone();
            let shared = Arc::clone(&self.nvme_async);
            std::thread::spawn(move || {
                let res = read_f64(&path).map(|v| v / 1000.0);
                if let Ok(mut guard) = shared.lock() {
                    if let Some(tc) = res {
                        guard.1 = Some(tc);
                        guard.2 = tc > 0.0 && tc < 150.0;
                    } else {
                        guard.2 = false;
                    }
                    guard.0 = false;
                }
            });
        }

        // 9. Network
        let (rx, tx, iface) = read_net_bytes();
        let net_dt = if self.last_net_time > 0.0 {
            now - self.last_net_time
        } else {
            1.0
        };
        if net_dt > 0.0 && self.last_net_rx > 0 {
            self.net_rx_rate = ((rx.saturating_sub(self.last_net_rx)) as f64 / net_dt).max(0.0);
            self.net_tx_rate = ((tx.saturating_sub(self.last_net_tx)) as f64 / net_dt).max(0.0);
        }
        self.last_net_rx = rx;
        self.last_net_tx = tx;
        self.last_net_time = now;
        self.primary_net_iface = iface;
        let rxr = self.net_rx_rate;
        let txr = self.net_tx_rate;
        Self::push_hist(&mut self.net_rx_history, rxr, hl);
        Self::push_hist(&mut self.net_tx_history, txr, hl);

        // 10. Diskstats + DailyIO
        if let Ok(ds) = fs::read_to_string("/proc/diskstats") {
            for line in ds.lines() {
                let p: Vec<_> = line.split_whitespace().collect();
                if p.len() >= 14 && p[2] == self.primary_disk_dev {
                    let reads: u64 = p[3].parse().unwrap_or(0);
                    let rsec: u64 = p[5].parse().unwrap_or(0);
                    let writes: u64 = p[7].parse().unwrap_or(0);
                    let wsec: u64 = p[9].parse().unwrap_or(0);
                    if self.last_diskstats_time > 0.0 && dt > 0.0 {
                        self.disk_read_mb_s = ((rsec.saturating_sub(self.last_disk_read_sectors)
                            as f64
                            * 512.0
                            / (1024.0 * 1024.0))
                            / dt)
                            .max(0.0);
                        self.disk_write_mb_s = ((wsec.saturating_sub(self.last_disk_write_sectors)
                            as f64
                            * 512.0
                            / (1024.0 * 1024.0))
                            / dt)
                            .max(0.0);
                        self.disk_read_iops =
                            (reads.saturating_sub(self.last_disk_reads) as f64 / dt).max(0.0);
                        self.disk_write_iops =
                            (writes.saturating_sub(self.last_disk_writes) as f64 / dt).max(0.0);
                    }
                    self.disk_total_read_gib = (rsec as f64 * 512.0) / 1024.0_f64.powi(3);
                    self.disk_total_write_gib = (wsec as f64 * 512.0) / 1024.0_f64.powi(3);
                    self.disk_total_ops_m = (reads + writes) as f64 / 1e6;
                    if let Some((dr, dw, partial)) =
                        self.daily_io.observe(&self.primary_disk_dev, rsec * 512, wsec * 512)
                    {
                        self.disk_today_read_bytes = Some(dr);
                        self.disk_today_write_bytes = Some(dw);
                        self.disk_today_partial = partial;
                    }
                    self.last_disk_reads = reads;
                    self.last_disk_writes = writes;
                    self.last_disk_read_sectors = rsec;
                    self.last_disk_write_sectors = wsec;
                    self.last_diskstats_time = now;
                    break;
                }
            }
        }

        if now - self.last_smart_poll >= 60.0
            && let Ok(mut g) = self.smart_async.lock()
            && !g.0
        {
            g.0 = true;
            self.last_smart_poll = now;
            let dev = self.primary_disk_dev.clone();
            let shared = Arc::clone(&self.smart_async);
            std::thread::spawn(move || {
                let res = nvme_smart(&dev);
                if let Ok(mut guard) = shared.lock() {
                    guard.1 = res;
                    guard.0 = false;
                }
            });
        }

        // 11. /proc/vmstat memory bus
        if let Ok(vm) = fs::read_to_string("/proc/vmstat") {
            let mut pgalloc = 0_u64;
            let mut pgfree = 0_u64;
            for line in vm.lines() {
                if line.starts_with("pgalloc_normal ") || line.starts_with("pgalloc_dma32 ") {
                    pgalloc += line.split_whitespace().nth(1).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                } else if line.starts_with("pgfree ") {
                    pgfree += line.split_whitespace().nth(1).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                }
            }
            if self.last_vm_time > 0.0 && dt > 0.0 {
                let dp = pgalloc.saturating_sub(self.last_pgalloc);
                let df = pgfree.saturating_sub(self.last_pgfree);
                let speed_mb = ((dp + df) as f64 * 4096.0 / 2.0) / (1024.0 * 1024.0) / dt;
                self.ram_speed_gbs = speed_mb / 1024.0;
                self.ram_mops = ((dp + df) as f64 / dt) / 1e6;
                self.ram_power_w = ((0.85
                    + 1.20 * (self.mem_percent / 100.0)
                    + 0.90 * (self.ram_speed_gbs / 10.0).min(1.0))
                    * 10.0)
                    .round()
                    / 10.0;
                self.ram_current_a =
                    ((self.ram_power_w / self.ram_volt_v.max(0.5)) * 10.0).round() / 10.0;
            }
            self.last_pgalloc = pgalloc;
            self.last_pgfree = pgfree;
            self.last_vm_time = now;
        }

        // 12. Disk usage every 5s
        if (now - self.last_disk_time >= 5.0) || force {
            self.last_disk_time = now;
            let cpath = CString::new("/").unwrap();
            let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
            if unsafe { libc::statvfs(cpath.as_ptr(), &mut st) } == 0 {
                let total_b = st.f_blocks as f64 * st.f_frsize as f64;
                let free_b = st.f_bavail as f64 * st.f_frsize as f64;
                let used_b = total_b - free_b;
                self.disk_total_gib = total_b / 1024.0_f64.powi(3);
                self.disk_used_gib = used_b / 1024.0_f64.powi(3);
                self.disk_free_gib = free_b / 1024.0_f64.powi(3);
                self.disk_percent = if total_b > 0.0 {
                    (used_b / total_b) * 100.0
                } else {
                    0.0
                };
            }
        }

        // 13. Uptime
        if let Ok(up) = fs::read_to_string("/proc/uptime")
            && let Some(secs) = up.split_whitespace().next().and_then(|s| s.parse::<f64>().ok())
        {
            self.uptime_seconds = secs;
            let s = secs as u64;
            let days = s / 86400;
            let hours = (s % 86400) / 3600;
            let mins = (s % 3600) / 60;
            self.uptime_str = if days > 0 {
                format!("{days}d {hours}h {mins}m")
            } else if hours > 0 {
                format!("{hours}h {mins}m")
            } else {
                format!("{mins}m")
            };
        }

        // 14. Governor & Driver
        let drv = self
            .cpu_drv_path
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let gov = self
            .cpu_gov_path
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if !drv.is_empty() && !gov.is_empty() {
            self.cpu_governor = format!("{drv} [{gov}]");
        } else if !drv.is_empty() || !gov.is_empty() {
            self.cpu_governor = if !drv.is_empty() { drv } else { gov };
        }

        // 15. Load avg & tasks
        if let Ok(la) = fs::read_to_string("/proc/loadavg") {
            let p: Vec<_> = la.split_whitespace().collect();
            if p.len() >= 4 {
                self.load_avg = format!("{} · {} · {}", p[0], p[1], p[2]);
                if let Ok(l1) = p[0].parse::<f64>() {
                    self.load_1m_percent = (l1 / self.cpu_cores.max(1) as f64) * 100.0;
                    if let Some((run_s, tot_s)) = p[3].split_once('/') {
                        self.procs_str = format!("{run_s} Run · {tot_s} Tasks");
                        self.load_queue_str = format!(
                            "QUEUE: {:3.1} RUNNABLE / {}C ({:2.0}%)",
                            l1, self.cpu_cores, self.load_1m_percent
                        );
                    }
                }
            }
        }
    }
}

fn read_f64(path: &Path) -> Option<f64> {
    fs::read_to_string(path).ok()?.trim().parse::<f64>().ok()
}

fn read_pressure(res: &str) -> Option<f64> {
    let text = fs::read_to_string(format!("/proc/pressure/{res}")).ok()?;
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        if fields.next() == Some("some") {
            for f in fields {
                if let Some(val) = f.strip_prefix("avg10=")
                    && let Ok(v) = val.parse::<f64>()
                    && (0.0..=100.0).contains(&v)
                {
                    return Some(v);
                }
            }
        }
    }
    None
}

fn read_net_bytes() -> (u64, u64, String) {
    let mut total_rx = 0_u64;
    let mut total_tx = 0_u64;
    let mut best_iface = String::new();
    let mut max_bytes = 0_u64;
    if let Ok(text) = fs::read_to_string("/proc/net/dev") {
        for line in text.lines().skip(2) {
            if let Some((iface, rest)) = line.split_once(':') {
                let iface = iface.trim();
                if iface == "lo" {
                    continue;
                }
                let stats: Vec<_> = rest.split_whitespace().collect();
                if stats.len() >= 9 {
                    let rx = stats[0].parse::<u64>().unwrap_or(0);
                    let tx = stats[8].parse::<u64>().unwrap_or(0);
                    total_rx += rx;
                    total_tx += tx;
                    if rx + tx >= max_bytes {
                        max_bytes = rx + tx;
                        best_iface = iface.to_string();
                    }
                }
            }
        }
    }
    (total_rx, total_tx, best_iface)
}
