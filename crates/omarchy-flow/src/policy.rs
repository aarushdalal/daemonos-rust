use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const TIERS: [&str; 3] = ["quiet", "standard", "extreme"];
pub const PROFILES: [&str; 3] = ["power-saver", "balanced", "performance"];
pub const MODES: [&str; 3] = ["adaptive", "silent", "focus"];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub smooth_seconds: f64,
    pub minimum_duration: f64,
    pub quiet_delay: f64,
    pub burst_delay: f64,
    pub medium_delay: f64,
    pub heavy_delay: f64,
    pub thermal_limit: f64,
    pub thermal_standard_bal_limit: f64,
    pub thermal_extreme_limit: f64,
    pub maximum_gap: f64,
    pub battery_floor: f64,
    pub battery_perf_floor: f64,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            smooth_seconds: 6.0,
            minimum_duration: 25.0,
            quiet_delay: 60.0,
            burst_delay: 2.0,
            medium_delay: 4.0,
            heavy_delay: 6.0,
            thermal_limit: 96.0,
            thermal_standard_bal_limit: 93.0,
            thermal_extreme_limit: 90.0,
            maximum_gap: 30.0,
            battery_floor: 20.0,
            battery_perf_floor: 30.0,
        }
    }
}

impl Policy {
    pub fn validate(&self) -> Result<(), String> {
        let checks = [
            ("smooth_seconds", self.smooth_seconds, 1.0, 120.0),
            ("minimum_duration", self.minimum_duration, 1.0, 600.0),
            ("quiet_delay", self.quiet_delay, 1.0, 600.0),
            ("burst_delay", self.burst_delay, 1.0, 60.0),
            ("medium_delay", self.medium_delay, 1.0, 120.0),
            ("heavy_delay", self.heavy_delay, 1.0, 600.0),
            ("thermal_limit", self.thermal_limit, 50.0, 105.0),
            ("thermal_standard_bal_limit", self.thermal_standard_bal_limit, 50.0, 102.0),
            ("thermal_extreme_limit", self.thermal_extreme_limit, 50.0, 100.0),
            ("maximum_gap", self.maximum_gap, 5.0, 120.0),
            ("battery_floor", self.battery_floor, 5.0, 50.0),
            ("battery_perf_floor", self.battery_perf_floor, 10.0, 80.0),
        ];
        for (name, val, low, high) in checks {
            if !val.is_finite() || !(low..=high).contains(&val) {
                return Err(format!("Invalid policy setting: {name}"));
            }
        }
        Ok(())
    }
}

fn tier_rank(t: &str) -> u8 {
    match t {
        "quiet" => 0,
        "standard" => 1,
        "extreme" => 2,
        _ => 0,
    }
}

fn prof_rank(p: &str) -> u8 {
    match p {
        "power-saver" => 0,
        "balanced" => 1,
        "performance" => 2,
        _ => 0,
    }
}

pub struct Engine {
    pub policy: Policy,
    pub mode: String,
    pub last_time: Option<f64>,
    pub last_on_ac: Option<bool>,
    pub ema: Option<f64>,
    pub proposal: Option<(&'static str, &'static str)>,
    pub proposal_since: Option<f64>,
    pub recommendation: Option<(String, String)>,
    pub changed_at: Option<f64>,
    pub observed: Option<(String, String)>,
    pub override_active: bool,
    pub hold_on_ac: Option<bool>,
    pub demand_since: Option<f64>,
    pub thermal_guard: bool,
    pub thermal_standard_bal: bool,
    pub thermal_extreme_capped: bool,
}

impl Engine {
    pub fn new(policy: Policy, mode: &str) -> Result<Self, String> {
        policy.validate()?;
        if !MODES.contains(&mode) {
            return Err(format!("Invalid flow mode: {mode}"));
        }
        Ok(Self {
            policy,
            mode: mode.to_string(),
            last_time: None,
            last_on_ac: None,
            ema: None,
            proposal: None,
            proposal_since: None,
            recommendation: None,
            changed_at: None,
            observed: None,
            override_active: false,
            hold_on_ac: None,
            demand_since: None,
            thermal_guard: false,
            thermal_standard_bal: false,
            thermal_extreme_capped: false,
        })
    }

    pub fn acknowledge_applied(&mut self, tier: &str, profile: &str) -> Result<(), String> {
        if !TIERS.contains(&tier) || !PROFILES.contains(&profile) {
            return Err("Invalid applied state".into());
        }
        self.observed = Some((tier.to_string(), profile.to_string()));
        Ok(())
    }

    pub fn update(&mut self, sample: &Value) -> Result<Value, String> {
        let p = &self.policy;

        let req_num = |key: &str, low: f64, high: f64| -> Result<f64, String> {
            let Some(v) = sample.get(key) else {
                return Err(format!("Invalid {key}"));
            };
            let Some(n) = v.as_f64() else {
                return Err(format!("Invalid {key}"));
            };
            if !n.is_finite() || !(low..=high).contains(&n) {
                return Err(format!("Invalid {key}"));
            }
            Ok(n)
        };
        let opt_num = |key: &str, low: f64, high: f64| -> Result<Option<f64>, String> {
            let Some(v) = sample.get(key) else {
                return Ok(None);
            };
            if v.is_null() {
                return Ok(None);
            }
            let Some(n) = v.as_f64() else {
                return Err(format!("Invalid {key}"));
            };
            if !n.is_finite() || !(low..=high).contains(&n) {
                return Err(format!("Invalid {key}"));
            }
            Ok(Some(n))
        };

        let now = req_num("time", 0.0, 1e15)?;
        let cpu = req_num("cpu", 0.0, 100.0)?;
        let core = opt_num("busiest_core", 0.0, 100.0)?;
        let busy_cores_opt = opt_num("busy_cores", 0.0, 256.0)?;
        let gpu = opt_num("gpu", 0.0, 100.0)?;
        let temperature = opt_num("temperature", -20.0, 150.0)?;
        let battery = opt_num("battery", 0.0, 100.0)?;
        let pressure = opt_num("memory_pressure", 0.0, 100.0)?;
        let cpu_pressure = opt_num("cpu_pressure", 0.0, 100.0)?;
        let io_pressure = opt_num("io_pressure", 0.0, 100.0)?;
        let iowait = opt_num("iowait", 0.0, 100.0)?.unwrap_or(0.0);
        let nice_share = opt_num("nice_share", 0.0, 1.0)?.unwrap_or(0.0);
        let task_class = sample
            .get("task_class")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let mode = sample
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or(&self.mode)
            .to_string();
        if !MODES.contains(&mode.as_str()) {
            return Err(format!("Invalid flow mode: {mode}"));
        }
        let Some(on_ac) = sample.get("on_ac").and_then(|v| v.as_bool()) else {
            return Err("Power source unknown".into());
        };
        let cur_tier = sample.get("tier").and_then(|v| v.as_str()).unwrap_or("");
        let cur_prof = sample.get("profile").and_then(|v| v.as_str()).unwrap_or("");
        if !TIERS.contains(&cur_tier) || !PROFILES.contains(&cur_prof) {
            return Err("Power policy unknown".into());
        }
        let current = (cur_tier.to_string(), cur_prof.to_string());

        if let Some(lt) = self.last_time
            && now <= lt
        {
            return Err("Samples must have increasing timestamps".into());
        }

        let mut reasons: Vec<String> = Vec::new();
        let power_source_changed = self.last_on_ac.is_some_and(|prev| prev != on_ac);
        if self.override_active
            && ((self.hold_on_ac.is_some() && self.hold_on_ac != Some(on_ac))
                || power_source_changed)
        {
            self.override_active = false;
            self.hold_on_ac = None;
            reasons.push("power source changed; manual hold released".into());
        }

        if power_source_changed {
            self.observed = Some(current.clone());
            self.proposal = None;
            self.proposal_since = None;
        } else {
            if let Some(ref obs) = self.observed
                && *obs != current
            {
                self.override_active = true;
                self.hold_on_ac = Some(on_ac);
            }
            self.observed = Some(current.clone());
        }

        self.last_on_ac = Some(on_ac);
        if self.recommendation.is_none() {
            self.recommendation = Some(current.clone());
            self.changed_at = Some(now);
        }

        let dt = self.last_time.map(|lt| now - lt).unwrap_or(0.0);
        let discontinuity = self.last_time.is_some() && dt > p.maximum_gap;
        if discontinuity {
            self.ema = None;
            self.proposal = None;
            self.demand_since = None;
            self.recommendation = Some(current.clone());
            self.changed_at = Some(now);
            reasons.push("sampling gap; dwell restarted".into());
        }

        let busy_cores = busy_cores_opt.unwrap_or_else(|| {
            if core.unwrap_or(0.0) >= 60.0 {
                1.0
            } else {
                0.0
            }
        });

        let demand = cpu
            .max(core.unwrap_or(0.0) * 0.50)
            .max(gpu.unwrap_or(0.0));
        let alpha = if self.ema.is_none() {
            1.0
        } else {
            1.0 - (-dt / p.smooth_seconds).exp()
        };
        let ema = match self.ema {
            None => demand,
            Some(prev) => prev + alpha * (demand - prev),
        };
        self.ema = Some(ema);
        self.last_time = Some(now);

        if let Some(temp) = temperature {
            if temp >= p.thermal_limit {
                self.thermal_guard = true;
            } else if temp <= p.thermal_limit - 5.0 {
                self.thermal_guard = false;
            }
            if temp >= p.thermal_standard_bal_limit {
                self.thermal_standard_bal = true;
            } else if temp <= p.thermal_standard_bal_limit - 5.0 {
                self.thermal_standard_bal = false;
            }
            if temp >= p.thermal_extreme_limit {
                self.thermal_extreme_capped = true;
            } else if temp <= p.thermal_extreme_limit - 5.0 {
                self.thermal_extreme_capped = false;
            }
        }

        let guard = self.thermal_guard;
        let low_battery = !on_ac && battery.is_some_and(|b| b <= p.battery_floor);
        let battery_allows_perf = on_ac || battery.is_none_or(|b| b > p.battery_perf_floor);
        let is_background_only = nice_share >= 0.65 && cpu < 65.0;

        let (heavy_cond, heavy_delay) = if mode == "focus" {
            (
                ema >= 55.0
                    || busy_cores >= 3.0
                    || gpu.unwrap_or(0.0) >= 55.0
                    || (cpu_pressure.unwrap_or(0.0) >= 8.0
                        && (cpu >= 25.0 || core.unwrap_or(0.0) >= 75.0)),
                (p.heavy_delay - 2.0).max(2.0),
            )
        } else {
            (
                ema >= 65.0
                    || busy_cores >= 4.0
                    || gpu.unwrap_or(0.0) >= 65.0
                    || (cpu_pressure.unwrap_or(0.0) >= 10.0
                        && (cpu >= 30.0 || core.unwrap_or(0.0) >= 85.0)),
                p.heavy_delay,
            )
        };

        let medium_cond = busy_cores >= 2.0
            || core.unwrap_or(0.0) >= 80.0
            || cpu >= 32.0
            || ema >= 32.0
            || gpu.unwrap_or(0.0) >= 45.0;
        let burst_cond = demand >= 35.0
            || cpu >= 18.0
            || ema >= 22.0
            || cpu_pressure.unwrap_or(0.0) >= 3.0
            || pressure.unwrap_or(0.0) >= 5.0
            || io_pressure.unwrap_or(0.0) >= 10.0
            || iowait >= 15.0;
        let light_cond = cpu >= 13.0 || gpu.unwrap_or(0.0) >= 18.0 || core.unwrap_or(0.0) >= 40.0;

        let rec_tier = self.recommendation.as_ref().unwrap().0.clone();

        let (target, delay): ((&'static str, &'static str), f64) = if guard || low_battery {
            reasons.push(if guard {
                "critical thermal emergency (>=96C)".into()
            } else {
                "battery reserve".into()
            });
            (("quiet", "power-saver"), 0.0)
        } else if mode == "silent" {
            if heavy_cond || medium_cond {
                reasons.push("silent mode cap (Quiet 100%)".into());
                (("quiet", "performance"), p.medium_delay)
            } else if burst_cond || light_cond {
                reasons.push("silent mode balanced (Quiet 75%)".into());
                (("quiet", "balanced"), p.burst_delay)
            } else {
                reasons.push("silent mode idle (Quiet 50%)".into());
                (("quiet", "power-saver"), p.quiet_delay)
            }
        } else if is_background_only && (burst_cond || medium_cond || heavy_cond) {
            reasons.push("background nice>=10 workload; capped at Standard Balanced".into());
            (("standard", "balanced"), p.burst_delay)
        } else if heavy_cond {
            let t = if on_ac && !self.thermal_extreme_capped && temperature.is_some() {
                reasons.push("sustained multi-core/GPU heavy demand on AC".into());
                ("extreme", "performance")
            } else if battery_allows_perf && !self.thermal_standard_bal {
                if temperature.is_none() {
                    reasons.push("temperature unavailable; capped at Standard Perf".into());
                } else if self.thermal_extreme_capped {
                    reasons.push("sustained demand; thermal cap at Standard Perf (>=90C)".into());
                } else {
                    reasons.push("heavy demand on battery (>30%); Standard Perf".into());
                }
                ("standard", "performance")
            } else {
                reasons.push(if self.thermal_standard_bal {
                    "elevated thermal cap (>=93C)".into()
                } else {
                    "battery conservation cap".into()
                });
                ("standard", "balanced")
            };
            (t, heavy_delay)
        } else if medium_cond {
            let t = if battery_allows_perf && !self.thermal_standard_bal {
                reasons.push(if self.thermal_extreme_capped {
                    "elevated thermal cap (>=90C)".into()
                } else {
                    "active compute / few-core burst".into()
                });
                ("standard", "performance")
            } else {
                reasons.push(if self.thermal_standard_bal {
                    "elevated thermal cap (>=93C)".into()
                } else {
                    "battery conservation cap".into()
                });
                ("standard", "balanced")
            };
            (t, p.medium_delay)
        } else if burst_cond {
            reasons.push("measured burst or pressure".into());
            (("standard", "balanced"), p.burst_delay)
        } else if light_cond {
            if mode == "focus" {
                reasons.push("focus mode minimum floor".into());
                (("standard", "balanced"), p.burst_delay)
            } else {
                reasons.push("light interactive / media activity".into());
                let d = if rec_tier == "quiet" {
                    p.burst_delay
                } else {
                    p.minimum_duration
                };
                (("quiet", "balanced"), d)
            }
        } else if mode == "focus" {
            reasons.push("focus mode floor (Standard Balanced)".into());
            (("standard", "balanced"), p.burst_delay)
        } else {
            reasons.push("sustained light demand".into());
            (("quiet", "power-saver"), p.quiet_delay)
        };

        if pressure.unwrap_or(0.0) >= 5.0 {
            reasons.push("memory contention; extra CPU power cannot resolve RAM pressure alone".into());
        }
        if io_pressure.unwrap_or(0.0) >= 10.0 || iowait >= 15.0 {
            reasons.push("I/O contention; no Extreme boost for disk stalls alone".into());
        }

        let needs_standard_floor =
            matches!(target.0, "standard" | "extreme") && !guard && !low_battery;
        if needs_standard_floor {
            if self.demand_since.is_none() {
                self.demand_since = Some(now);
            }
        } else {
            self.demand_since = None;
        }

        if self.proposal != Some(target) {
            self.proposal = Some(target);
            self.proposal_since = Some(now);
        }

        if self.override_active && !(guard || low_battery) {
            if self.recommendation.as_ref() != Some(&current) {
                self.changed_at = Some(now);
            }
            self.recommendation = Some(current.clone());
            let scope = match self.hold_on_ac {
                Some(true) => "AC",
                Some(false) => "BAT",
                None => "manual",
            };
            reasons.push(format!(
                "manual hold active ({scope}); auto-releases on power change"
            ));
        } else {
            let cur_rec = self.recommendation.clone().unwrap();
            let upgrading = (tier_rank(target.0), prof_rank(target.1))
                > (tier_rank(&cur_rec.0), prof_rank(&cur_rec.1));

            if needs_standard_floor
                && cur_rec.0 == "quiet"
                && now - self.demand_since.unwrap_or(now) >= p.burst_delay
            {
                self.recommendation = Some(("standard".into(), "balanced".into()));
                self.changed_at = Some(now);
            }

            let cur_rec = self.recommendation.clone().unwrap();
            if (target.0 != cur_rec.0 || target.1 != cur_rec.1)
                && now - self.proposal_since.unwrap_or(now) >= delay
                && (guard
                    || low_battery
                    || upgrading
                    || now - self.changed_at.unwrap_or(now) >= p.minimum_duration)
            {
                self.recommendation = Some((target.0.into(), target.1.into()));
                self.changed_at = Some(now);
            }
        }

        if self.override_active && (guard || low_battery) {
            reasons.push("manual hold retained; protective advisory only".into());
        }

        let final_rec = self.recommendation.as_ref().unwrap();
        Ok(json!({
            "schema": 1,
            "mode": "advisory",
            "flow_mode": mode,
            "time": now,
            "current": { "tier": current.0, "profile": current.1 },
            "recommended": { "tier": final_rec.0, "profile": final_rec.1 },
            "candidate": { "tier": target.0, "profile": target.1 },
            "smoothed_demand": (ema * 100.0).round() / 100.0,
            "busy_cores": busy_cores as i64,
            "task_class": task_class.unwrap_or_else(|| if is_background_only { "background".into() } else { "measured".into() }),
            "manual_override": self.override_active,
            "hold_on_ac": self.hold_on_ac,
            "reasons": reasons,
            "applied": false,
        }))
    }
}
