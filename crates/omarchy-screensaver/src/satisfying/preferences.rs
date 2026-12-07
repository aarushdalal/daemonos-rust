use crate::config::Config;
use crate::satisfying::settings::{atomic_json, effect_spec, validate, validate_preset, ALL_SATISFYING_EFFECTS};
use anyhow::{bail, Result};
use clap::Parser;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub fn default_preset() -> Value {
    json!({
        "version": 1,
        "quality": "balanced",
        "seed": 1,
        "favorites": [],
        "disabled": [],
        "playlist": [],
        "effects": {}
    })
}

pub fn default_config_path() -> PathBuf {
    Config::config_dir().join("satisfying.json")
}

pub struct Preferences {
    pub path: PathBuf,
    pub data: Value,
}

impl Preferences {
    pub fn load(path: Option<&Path>) -> Result<Self> {
        let target = path.map(PathBuf::from).unwrap_or_else(default_config_path);
        let data = if !target.exists() {
            default_preset()
        } else {
            let txt = fs::read_to_string(&target)?;
            let v: Value = serde_json::from_str(&txt)?;
            validate_preset(&v)?;
            v
        };
        Ok(Self { path: target, data })
    }

    pub fn save(&self) -> Result<()> {
        validate_preset(&self.data)?;
        atomic_json(&self.path, &self.data)
    }

    pub fn quality(&self) -> &str {
        self.data
            .get("quality")
            .and_then(|v| v.as_str())
            .unwrap_or("balanced")
    }

    pub fn seed(&self) -> u64 {
        self.data
            .get("seed")
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
    }

    pub fn effect_params(&self, effect: &str) -> Map<String, Value> {
        self.data
            .get("effects")
            .and_then(|e| e.get(effect))
            .and_then(|m| m.as_object())
            .cloned()
            .unwrap_or_default()
    }

    fn check_effect(effect: &str) -> Result<()> {
        if effect_spec(effect).is_none() {
            bail!("Unknown effect: {effect}");
        }
        Ok(())
    }

    fn string_list_mut(&mut self, key: &str) -> &mut Vec<Value> {
        let obj = self.data.as_object_mut().unwrap();
        if !obj.get(key).is_some_and(|v| v.is_array()) {
            obj.insert(key.into(), Value::Array(Vec::new()));
        }
        obj.get_mut(key).unwrap().as_array_mut().unwrap()
    }

    pub fn toggle_favorite(&mut self, effect: &str) -> Result<bool> {
        Self::check_effect(effect)?;
        let favs = self.string_list_mut("favorites");
        if let Some(pos) = favs.iter().position(|v| v.as_str() == Some(effect)) {
            favs.remove(pos);
            Ok(false)
        } else {
            favs.push(Value::String(effect.to_string()));
            Ok(true)
        }
    }

    pub fn set_enabled(&mut self, effect: &str, enabled: bool) -> Result<()> {
        Self::check_effect(effect)?;
        let disabled = self.string_list_mut("disabled");
        let pos = disabled.iter().position(|v| v.as_str() == Some(effect));
        if enabled {
            if let Some(i) = pos {
                disabled.remove(i);
            }
        } else if pos.is_none() {
            disabled.push(Value::String(effect.to_string()));
        }
        Ok(())
    }

    pub fn set_playlist(&mut self, playlist: &[String]) -> Result<()> {
        for eff in playlist {
            if effect_spec(eff).is_none() {
                bail!("Unknown effect in playlist: {eff}");
            }
        }
        self.data
            .as_object_mut()
            .unwrap()
            .insert(
                "playlist".into(),
                Value::Array(playlist.iter().cloned().map(Value::String).collect()),
            );
        Ok(())
    }

    pub fn get_random_choice(&self, seed: Option<u64>) -> Result<String> {
        let disabled: HashSet<&str> = self
            .data
            .get("disabled")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        let candidates: Vec<&str> = ALL_SATISFYING_EFFECTS
            .iter()
            .copied()
            .filter(|e| !disabled.contains(e))
            .collect();
        if candidates.is_empty() {
            bail!("No enabled effects available to select");
        }
        let s = seed.unwrap_or_else(|| self.seed());
        let mut rng = StdRng::seed_from_u64(s);
        let idx = rng.gen_range(0..candidates.len());
        Ok(candidates[idx].to_string())
    }

    pub fn set_quality(&mut self, quality: &str) -> Result<()> {
        if !matches!(quality, "eco" | "balanced" | "quality") {
            bail!("Unknown quality: {quality}");
        }
        self.data
            .as_object_mut()
            .unwrap()
            .insert("quality".into(), Value::String(quality.to_string()));
        Ok(())
    }

    pub fn set_seed(&mut self, seed: i64) -> Result<()> {
        if !(0..(1 << 24)).contains(&seed) {
            bail!("Invalid seed: {seed}");
        }
        self.data
            .as_object_mut()
            .unwrap()
            .insert("seed".into(), Value::from(seed));
        Ok(())
    }

    pub fn set_effect_param(&mut self, effect: &str, key: &str, val: Value) -> Result<()> {
        Self::check_effect(effect)?;
        let mut current = self.effect_params(effect);
        current.insert(key.to_string(), val);
        let validated = validate(effect, Some(&current))?;
        let obj = self.data.as_object_mut().unwrap();
        if !obj.get("effects").is_some_and(|v| v.is_object()) {
            obj.insert("effects".into(), Value::Object(Map::new()));
        }
        let eff_map = obj.get_mut("effects").unwrap().as_object_mut().unwrap();
        let map: Map<String, Value> = validated.into_iter().collect();
        eff_map.insert(effect.to_string(), Value::Object(map));
        Ok(())
    }

    pub fn reset_effect(&mut self, effect: &str) -> Result<()> {
        Self::check_effect(effect)?;
        if let Some(effs) = self
            .data
            .as_object_mut()
            .and_then(|o| o.get_mut("effects"))
            .and_then(|v| v.as_object_mut())
        {
            effs.remove(effect);
        }
        let disabled = self.string_list_mut("disabled");
        if let Some(i) = disabled.iter().position(|v| v.as_str() == Some(effect)) {
            disabled.remove(i);
        }
        Ok(())
    }

    pub fn reset_all(&mut self) {
        let defs = default_preset();
        let obj = self.data.as_object_mut().unwrap();
        for k in ["quality", "seed", "favorites", "disabled", "playlist", "effects"] {
            if let Some(v) = defs.get(k) {
                obj.insert(k.into(), v.clone());
            }
        }
    }

    pub fn import_preset(&mut self, source: &Path) -> Result<()> {
        let txt = fs::read_to_string(source)?;
        let incoming: Value = serde_json::from_str(&txt)?;
        validate_preset(&incoming)?;
        let preserve = ["version", "quality", "seed", "favorites", "disabled", "playlist", "effects"];
        let mut merged = Map::new();
        if let Some(cur) = self.data.as_object() {
            for (k, v) in cur {
                if !preserve.contains(&k.as_str()) {
                    merged.insert(k.clone(), v.clone());
                }
            }
        }
        if let Some(inc) = incoming.as_object() {
            for (k, v) in inc {
                merged.insert(k.clone(), v.clone());
            }
        }
        self.data = Value::Object(merged);
        self.save()
    }

    pub fn export_preset(&self, dest: &Path) -> Result<()> {
        validate_preset(&self.data)?;
        atomic_json(dest, &self.data)
    }
}

fn parse_val(raw: &str) -> Value {
    if let Ok(v) = serde_json::from_str::<Value>(raw) {
        return v;
    }
    let low = raw.to_lowercase();
    if low == "true" || low == "yes" {
        return Value::Bool(true);
    }
    if low == "false" || low == "no" {
        return Value::Bool(false);
    }
    Value::String(raw.to_string())
}

#[derive(Parser, Debug)]
#[command(name = "daemon-satisfying-preferences", about = "Collection settings backend for DAEMON Satisfying studio.")]
pub struct PrefCli {
    #[arg(long)]
    state: Option<PathBuf>,
    #[arg(long, value_name = "EFFECT")]
    toggle_favorite: Option<String>,
    #[arg(long, value_name = "EFFECT")]
    enable: Option<String>,
    #[arg(long, value_name = "EFFECT")]
    disable: Option<String>,
    #[arg(long)]
    playlist: Option<String>,
    #[arg(long)]
    random_choice: bool,
    #[arg(long)]
    seed: Option<i64>,
    #[arg(long, value_parser = ["eco", "balanced", "quality"])]
    quality: Option<String>,
    #[arg(long, num_args = 1..=2, value_name = "ARG")]
    set_param: Vec<String>,
    #[arg(long, value_name = "EFFECT")]
    reset: Option<String>,
    #[arg(long)]
    reset_all: bool,
    #[arg(long = "import", value_name = "PATH")]
    import_path: Option<PathBuf>,
    #[arg(long = "export", value_name = "PATH")]
    export_path: Option<PathBuf>,
    #[arg(long)]
    show: bool,
}

pub fn run_preferences_cli(args: &[String]) -> i32 {
    let no_args = args.len() <= 1;
    let parsed = match PrefCli::try_parse_from(args) {
        Ok(p) => p,
        Err(e) => {
            let _ = e.print();
            return if e.use_stderr() { 2 } else { 0 };
        }
    };

    let Ok(mut pref) = Preferences::load(parsed.state.as_deref()) else {
        eprintln!("Error loading preferences");
        return 1;
    };

    let res: Result<()> = (|| {
        let mut modified = false;
        if let Some(ref ip) = parsed.import_path {
            pref.import_preset(ip)?;
            modified = false;
        }
        if let Some(ref eff) = parsed.toggle_favorite {
            let s = pref.toggle_favorite(eff)?;
            println!("Favorite {eff}: {}", if s { "added" } else { "removed" });
            modified = true;
        }
        if let Some(ref eff) = parsed.enable {
            pref.set_enabled(eff, true)?;
            println!("Enabled {eff}");
            modified = true;
        }
        if let Some(ref eff) = parsed.disable {
            pref.set_enabled(eff, false)?;
            println!("Disabled {eff}");
            modified = true;
        }
        if let Some(ref pl) = parsed.playlist {
            let items: Vec<String> = pl
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            pref.set_playlist(&items)?;
            println!("Playlist set ({} items)", items.len());
            modified = true;
        }
        if let Some(ref q) = parsed.quality {
            pref.set_quality(q)?;
            println!("Quality set: {q}");
            modified = true;
        }
        if let Some(seed) = parsed.seed
            && !parsed.random_choice
        {
            pref.set_seed(seed)?;
            println!("Seed set: {seed}");
            modified = true;
        }
        if !parsed.set_param.is_empty() {
            let mut idx = 0;
            while idx < parsed.set_param.len() {
                let first = &parsed.set_param[idx];
                let (eff, kv) = if let Some((e, kv)) = first.split_once(':') {
                    idx += 1;
                    (e.to_string(), kv.to_string())
                } else if let Some((part1, val)) = first.split_once('=') {
                    idx += 1;
                    if let Some((e, k)) = part1.split_once('.') {
                        (e.to_string(), format!("{k}={val}"))
                    } else {
                        (part1.to_string(), format!("={val}"))
                    }
                } else if idx + 1 < parsed.set_param.len() {
                    let kv = parsed.set_param[idx + 1].clone();
                    idx += 2;
                    (first.clone(), kv)
                } else {
                    bail!("Malformed set-param argument: {first}");
                };
                let (k, vs) = kv
                    .split_once('=')
                    .ok_or_else(|| anyhow::anyhow!("Expected KEY=VALUE, got {kv}"))?;
                pref.set_effect_param(&eff, k, parse_val(vs))?;
                println!("Set parameter for {eff}: {k}={vs}");
            }
            modified = true;
        }
        if let Some(ref eff) = parsed.reset {
            pref.reset_effect(eff)?;
            println!("Reset {eff} to defaults");
            modified = true;
        }
        if parsed.reset_all {
            pref.reset_all();
            println!("Reset all settings to defaults");
            modified = true;
        }
        if let Some(ref ep) = parsed.export_path {
            pref.export_preset(ep)?;
            println!("Exported preset to {}", ep.display());
        }
        if modified {
            pref.save()?;
        }
        if parsed.random_choice {
            let ch = pref.get_random_choice(parsed.seed.map(|s| s.max(0) as u64))?;
            println!("{ch}");
        }
        if parsed.show || no_args {
            println!("{}", serde_json::to_string_pretty(&pref.data)?);
        }
        Ok(())
    })();

    match res {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Error: {e}");
            1
        }
    }
}
