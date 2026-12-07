use anyhow::{bail, Result};
use omarchy_core::io::atomic_write_str;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub struct ParamSpec {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub is_int: bool,
}

pub const COMMON_PARAMS: &[ParamSpec] = &[
    ParamSpec { name: "brightness", min: 0.03, max: 1.0, default: 0.90, is_int: false },
    ParamSpec { name: "speed", min: 0.1, max: 3.0, default: 1.0, is_int: false },
];

pub fn effect_spec(effect: &str) -> Option<&'static [ParamSpec]> {
    Some(match effect {
        "harmonograph" => &[
            ParamSpec { name: "frequency_ratio", min: 1.0, max: 7.0, default: 3.0, is_int: false },
            ParamSpec { name: "damping", min: 0.0, max: 0.04, default: 0.006, is_int: false },
            ParamSpec { name: "line_width", min: 0.4, max: 2.0, default: 1.15, is_int: false },
        ],
        "infinite_ripples" => &[
            ParamSpec { name: "frequency", min: 0.2, max: 2.0, default: 1.0, is_int: false },
            ParamSpec { name: "amplitude", min: 0.1, max: 2.0, default: 1.0, is_int: false },
            ParamSpec { name: "source_count", min: 1.0, max: 4.0, default: 3.0, is_int: true },
            ParamSpec { name: "wave_speed", min: 0.5, max: 1.4, default: 1.0, is_int: false },
            ParamSpec { name: "reflectivity", min: 0.1, max: 1.0, default: 0.7, is_int: false },
        ],
        "ink_singularity" => &[
            ParamSpec { name: "density", min: 2.0, max: 6.0, default: 4.0, is_int: true },
            ParamSpec { name: "vortex_strength", min: 0.1, max: 2.0, default: 0.6, is_int: false },
            ParamSpec { name: "trail_persistence", min: 0.1, max: 1.5, default: 0.6, is_int: false },
        ],
        "the_perfect_machine" => &[
            ParamSpec { name: "finish", min: 0.1, max: 1.0, default: 0.7, is_int: false },
            ParamSpec { name: "camera_angle", min: -0.4, max: 0.6, default: 0.28, is_int: false },
        ],
        "zen_geometry" => &[
            ParamSpec { name: "complexity", min: 3.0, max: 16.0, default: 9.0, is_int: true },
            ParamSpec { name: "symmetry", min: 3.0, max: 12.0, default: 7.0, is_int: true },
            ParamSpec { name: "pattern_family", min: 0.0, max: 2.0, default: 0.0, is_int: true },
            ParamSpec { name: "line_width", min: 0.4, max: 2.0, default: 0.8, is_int: false },
        ],
        "liquid_obsidian" => &[
            ParamSpec { name: "droplet_count", min: 3.0, max: 12.0, default: 6.0, is_int: true },
            ParamSpec { name: "roughness", min: 0.1, max: 1.0, default: 0.4, is_int: false },
        ],
        "mechanical_eternity" => &[
            ParamSpec { name: "rotation_speed", min: 0.2, max: 2.0, default: 1.0, is_int: false },
            ParamSpec { name: "finish", min: 0.1, max: 1.0, default: 0.7, is_int: false },
        ],
        "fractal_bloom" => &[
            ParamSpec { name: "recursion_depth", min: 3.0, max: 8.0, default: 6.0, is_int: true },
            ParamSpec { name: "symmetry", min: 3.0, max: 10.0, default: 6.0, is_int: true },
            ParamSpec { name: "line_width", min: 0.3, max: 2.0, default: 0.8, is_int: false },
        ],
        "silk_continuum" => &[
            ParamSpec { name: "ribbon_count", min: 1.0, max: 3.0, default: 2.0, is_int: true },
            ParamSpec { name: "ribbon_width", min: 0.015, max: 0.07, default: 0.045, is_int: false },
            ParamSpec { name: "stiffness", min: 0.2, max: 1.0, default: 0.6, is_int: false },
        ],
        "particle_architect" => &[
            ParamSpec { name: "particle_count", min: 400.0, max: 4000.0, default: 1800.0, is_int: true },
            ParamSpec { name: "formation_speed", min: 0.3, max: 2.0, default: 1.0, is_int: false },
        ],
        "harmonic_sculpture" => &[
            ParamSpec { name: "wave_complexity", min: 1.0, max: 8.0, default: 3.0, is_int: true },
            ParamSpec { name: "curve_density", min: 0.3, max: 2.0, default: 1.0, is_int: false },
        ],
        "midnight_rain" => &[
            ParamSpec { name: "rain_intensity", min: 0.2, max: 3.0, default: 1.0, is_int: false },
            ParamSpec { name: "surface_friction", min: 0.1, max: 1.0, default: 0.5, is_int: false },
        ],
        "circuit_genesis" => &[
            ParamSpec { name: "density", min: 80.0, max: 500.0, default: 240.0, is_int: true },
            ParamSpec { name: "trace_width", min: 0.4, max: 2.0, default: 0.85, is_int: false },
        ],
        "event_horizon" => &[
            ParamSpec { name: "star_density", min: 0.02, max: 0.25, default: 0.10, is_int: false },
            ParamSpec { name: "lensing", min: 0.2, max: 3.0, default: 1.0, is_int: false },
        ],
        "infinite_marble_machine" => &[
            ParamSpec { name: "route", min: 0.0, max: 2.0, default: 1.0, is_int: true },
            ParamSpec { name: "marble_speed", min: 0.3, max: 2.0, default: 1.0, is_int: false },
        ],
        "domino_architect" => &[
            ParamSpec { name: "branch_count", min: 3.0, max: 9.0, default: 6.0, is_int: true },
            ParamSpec { name: "fall_speed", min: 0.2, max: 1.0, default: 0.5, is_int: false },
        ],
        "mercury_garden" => &[
            ParamSpec { name: "droplet_count", min: 4.0, max: 16.0, default: 12.0, is_int: true },
            ParamSpec { name: "roughness", min: 0.1, max: 1.0, default: 0.3, is_int: false },
            ParamSpec { name: "attraction", min: 0.3, max: 2.0, default: 1.0, is_int: false },
        ],
        "ink_choreography" => &[
            ParamSpec { name: "density", min: 2.0, max: 6.0, default: 4.0, is_int: true },
            ParamSpec { name: "vortex_strength", min: 0.1, max: 2.0, default: 0.6, is_int: false },
            ParamSpec { name: "trail_persistence", min: 0.1, max: 1.5, default: 0.6, is_int: false },
        ],
        "infinite_zen_garden" => &[
            ParamSpec { name: "tines", min: 3.0, max: 12.0, default: 7.0, is_int: true },
            ParamSpec { name: "groove_depth", min: 0.2, max: 2.0, default: 1.0, is_int: false },
        ],
        "wave_field" => &[
            ParamSpec { name: "pin_density", min: 24.0, max: 52.0, default: 36.0, is_int: true },
            ParamSpec { name: "wave_amplitude", min: 0.02, max: 0.16, default: 0.13, is_int: false },
            ParamSpec { name: "wavelength", min: 0.5, max: 2.0, default: 1.0, is_int: false },
        ],
        "orbital_synchronization" => &[
            ParamSpec { name: "ring_count", min: 4.0, max: 13.0, default: 10.0, is_int: true },
            ParamSpec { name: "rotation_speed", min: 0.3, max: 2.0, default: 1.0, is_int: false },
        ],
        "infinite_origami" => &[
            ParamSpec { name: "fold_count", min: 4.0, max: 16.0, default: 10.0, is_int: true },
            ParamSpec { name: "fold_speed", min: 0.3, max: 2.0, default: 1.0, is_int: false },
        ],
        "monolithic_construction" => &[
            ParamSpec { name: "assembly_speed", min: 0.3, max: 2.0, default: 1.0, is_int: false },
            ParamSpec { name: "block_scale", min: 0.7, max: 1.0, default: 1.0, is_int: false },
        ],
        "circuit_weaver" => &[
            ParamSpec { name: "node_count", min: 6.0, max: 20.0, default: 12.0, is_int: true },
            ParamSpec { name: "obstacle_density", min: 0.0, max: 0.25, default: 0.12, is_int: false },
            ParamSpec { name: "route_speed", min: 0.3, max: 2.0, default: 1.0, is_int: false },
        ],
        _ => return None,
    })
}

pub const ALL_SATISFYING_EFFECTS: &[&str] = &[
    "circuit_genesis",
    "circuit_weaver",
    "domino_architect",
    "event_horizon",
    "fractal_bloom",
    "harmonic_sculpture",
    "harmonograph",
    "infinite_marble_machine",
    "infinite_origami",
    "infinite_ripples",
    "infinite_zen_garden",
    "ink_choreography",
    "ink_singularity",
    "liquid_obsidian",
    "mechanical_eternity",
    "mercury_garden",
    "midnight_rain",
    "monolithic_construction",
    "orbital_synchronization",
    "particle_architect",
    "silk_continuum",
    "the_perfect_machine",
    "wave_field",
    "zen_geometry",
];

pub fn validate(effect: &str, params: Option<&Map<String, Value>>) -> Result<BTreeMap<String, Value>> {
    let Some(spec_list) = effect_spec(effect) else {
        bail!("Unknown effect: {effect}");
    };
    let empty = Map::new();
    let params = params.unwrap_or(&empty);
    let mut allowed: Vec<ParamSpec> = Vec::with_capacity(COMMON_PARAMS.len() + spec_list.len());
    allowed.extend_from_slice(COMMON_PARAMS);
    allowed.extend_from_slice(spec_list);

    let mut allowed_names: HashSet<&'static str> = HashSet::new();
    let mut result = BTreeMap::new();
    for ps in allowed {
        allowed_names.insert(ps.name);
        let val = match params.get(ps.name) {
            Some(v) => {
                if v.is_boolean() {
                    bail!("{} must be finite numeric", ps.name);
                }
                let Some(num) = v.as_f64() else {
                    bail!("{} must be finite numeric", ps.name);
                };
                if !num.is_finite() {
                    bail!("{} must be finite numeric", ps.name);
                }
                num
            }
            None => ps.default,
        };
        if val < ps.min || val > ps.max {
            bail!("{} must be between {} and {}", ps.name, ps.min, ps.max);
        }
        if ps.is_int {
            if (val.round() - val).abs() > 1e-9 {
                bail!("{} must be an integer", ps.name);
            }
            result.insert(ps.name.to_string(), Value::from(val as i64));
        } else {
            result.insert(ps.name.to_string(), Value::from(val));
        }
    }

    for bkey in ["reduced_motion", "monochrome"] {
        let bv = match params.get(bkey) {
            Some(v) => v.as_bool().ok_or_else(|| anyhow::anyhow!("{bkey} must be boolean"))?,
            None => false,
        };
        result.insert(bkey.to_string(), Value::Bool(bv));
    }

    if let Some(pal) = params.get("custom_palette") {
        let arr = pal
            .as_array()
            .filter(|a| a.len() == 3)
            .ok_or_else(|| anyhow::anyhow!("custom_palette must be three finite channels in [0,1]"))?;
        for ch in arr {
            if ch.is_boolean() {
                bail!("custom_palette must be three finite channels in [0,1]");
            }
            let n = ch
                .as_f64()
                .filter(|x| x.is_finite() && (0.0..=1.0).contains(x))
                .ok_or_else(|| anyhow::anyhow!("custom_palette must be three finite channels in [0,1]"))?;
            let _ = n;
        }
        result.insert("custom_palette".into(), pal.clone());
    }

    let mut unknown: Vec<&str> = params
        .keys()
        .map(String::as_str)
        .filter(|k| {
            !allowed_names.contains(k)
                && *k != "reduced_motion"
                && *k != "monochrome"
                && *k != "custom_palette"
        })
        .collect();
    unknown.sort_unstable();
    if !unknown.is_empty() {
        bail!("Unsupported parameters: {}", unknown.join(","));
    }

    Ok(result)
}

pub fn validate_preset(data: &Value) -> Result<()> {
    let obj = data
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("Unsupported preset format"))?;
    if obj.get("version").and_then(|v| v.as_i64()) != Some(1) {
        bail!("Unsupported preset format");
    }
    let quality = obj
        .get("quality")
        .and_then(|v| v.as_str())
        .unwrap_or("balanced");
    if !matches!(quality, "eco" | "balanced" | "quality") {
        bail!("Unknown quality");
    }
    if let Some(eff_val) = obj.get("effects") {
        let eff_obj = eff_val
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("effects must be an object"))?;
        for (eff, pv) in eff_obj {
            let pm = pv
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("effect params must be an object"))?;
            validate(eff, Some(pm))?;
        }
    }
    for field in ["favorites", "disabled", "playlist"] {
        if let Some(fv) = obj.get(field) {
            let arr = fv
                .as_array()
                .ok_or_else(|| anyhow::anyhow!("Invalid {field}"))?;
            for item in arr {
                let s = item
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("Invalid {field}"))?;
                if effect_spec(s).is_none() {
                    bail!("Invalid {field}");
                }
            }
        }
    }
    if let Some(seed_v) = obj.get("seed") {
        if seed_v.is_boolean() {
            bail!("Invalid seed");
        }
        let s = seed_v
            .as_i64()
            .ok_or_else(|| anyhow::anyhow!("Invalid seed"))?;
        if !(0..(1 << 24)).contains(&s) {
            bail!("Invalid seed");
        }
    }
    Ok(())
}

pub fn atomic_json(path: &Path, data: &Value) -> Result<()> {
    let mut s = serde_json::to_string_pretty(data)?;
    s.push('\n');
    atomic_write_str(path, &s)
}
