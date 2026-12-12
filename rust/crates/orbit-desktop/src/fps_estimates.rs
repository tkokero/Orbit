//! Offline hardware FPS modeling and publisher FPS reference catalog.
use crate::system_info;
use serde_json::{Value, json};
use std::{
    sync::LazyLock,
    time::{SystemTime, UNIX_EPOCH},
};

struct Resolution {
    id: &'static str,
    width: f64,
    height: f64,
}

struct Preset {
    id: &'static str,
    cost: f64,
}

const RESOLUTIONS: &[Resolution] = &[
    Resolution { id: "720p", width: 1280.0, height: 720.0 },
    Resolution { id: "1080p", width: 1920.0, height: 1080.0 },
    Resolution { id: "1440p", width: 2560.0, height: 1440.0 },
    Resolution { id: "4K", width: 3840.0, height: 2160.0 },
];

const PRESETS: &[Preset] = &[
    Preset { id: "low", cost: 0.55 },
    Preset { id: "medium", cost: 0.75 },
    Preset { id: "high", cost: 1.0 },
    Preset { id: "ultra", cost: 1.3 },
];

struct Anchor {
    resolution: &'static str,
    preset: &'static str,
    fps: f64,
    cpu: &'static str,
    gpu: &'static str,
    ram: f64,
}

struct PublisherProfile {
    match_kind: &'static str,
    name: &'static str,
    source: &'static str,
    url: &'static str,
    cpu_share: f64,
    anchors: &'static [Anchor],
}

const PROFILES: &[PublisherProfile] = &[
    PublisherProfile {
        match_kind: "cyberpunk2077",
        name: "Cyberpunk 2077 · Update 2.0+",
        source: "CD PROJEKT RED",
        url: "https://support.cdprojektred.com/en/cyberpunk/pc/sp-technical/issue/1556/cyberpunk-2077-system-requirements",
        cpu_share: 0.25,
        anchors: &[
            Anchor { resolution: "1080p", preset: "low", fps: 30.0, cpu: "Core i7-6700", gpu: "GTX 1060", ram: 12.0 },
            Anchor { resolution: "1080p", preset: "high", fps: 60.0, cpu: "Core i7-12700", gpu: "RTX 2060 SUPER", ram: 16.0 },
            Anchor { resolution: "4K", preset: "ultra", fps: 60.0, cpu: "Core i9-12900", gpu: "RTX 3080", ram: 20.0 },
        ],
    },
    PublisherProfile {
        match_kind: "ghost-tsushima",
        name: "Ghost of Tsushima Director’s Cut",
        source: "Nixxes / PlayStation",
        url: "https://blog.playstation.com/2024/04/17/ghost-of-tsushima-directors-cut-pc-cross-play-and-system-requirements-revealed/",
        cpu_share: 0.2,
        anchors: &[
            Anchor { resolution: "720p", preset: "low", fps: 30.0, cpu: "Core i3-7100", gpu: "GTX 960", ram: 8.0 },
            Anchor { resolution: "1080p", preset: "medium", fps: 60.0, cpu: "Core i5-8600", gpu: "RTX 2060", ram: 16.0 },
            Anchor { resolution: "1440p", preset: "high", fps: 60.0, cpu: "Core i5-11400", gpu: "RTX 3070", ram: 16.0 },
            Anchor { resolution: "4K", preset: "high", fps: 30.0, cpu: "Core i5-11400", gpu: "RTX 3070", ram: 16.0 },
            Anchor { resolution: "4K", preset: "ultra", fps: 60.0, cpu: "Core i5-11400", gpu: "RTX 4080", ram: 16.0 },
        ],
    },
    PublisherProfile {
        match_kind: "ac-mirage",
        name: "Assassin’s Creed Mirage",
        source: "Ubisoft",
        url: "https://news.ubisoft.com/en-us/article/5HKZEQn6zdHlK4LpgfwVdp",
        cpu_share: 0.25,
        anchors: &[
            Anchor { resolution: "1080p", preset: "low", fps: 30.0, cpu: "Core i7-4790K", gpu: "GTX 1060", ram: 8.0 },
            Anchor { resolution: "1080p", preset: "high", fps: 60.0, cpu: "Core i7-8700K", gpu: "GTX 1660 TI", ram: 16.0 },
            Anchor { resolution: "1440p", preset: "high", fps: 60.0, cpu: "Core i7-9700K", gpu: "RTX 2070", ram: 16.0 },
            Anchor { resolution: "4K", preset: "ultra", fps: 60.0, cpu: "Core i5-11600K", gpu: "RTX 3080", ram: 16.0 },
        ],
    },
];

const GPU_WEIGHTS: &[(&str, f64)] = &[
    ("RTX 5090", 12.0), ("RTX 5080", 7.2), ("RTX 5070 TI", 6.5), ("RTX 5070", 5.3), ("RTX 5060 TI", 3.8), ("RTX 5060", 3.2),
    ("RTX 4090", 10.0), ("RTX 4080 SUPER", 7.0), ("RTX 4080", 6.7), ("RTX 4070 TI SUPER", 6.0), ("RTX 4070 TI", 5.7), ("RTX 4070 SUPER", 5.2), ("RTX 4070", 4.5), ("RTX 4060 TI", 3.4), ("RTX 4060", 2.7),
    ("RTX 3090", 5.8), ("RTX 3080 TI", 5.6), ("RTX 3080", 5.2), ("RTX 3070 TI", 4.1), ("RTX 3070", 3.8), ("RTX 3060 TI", 3.3), ("RTX 3060", 2.6), ("RTX 3050", 1.7),
    ("RTX 2080 TI", 3.7), ("RTX 2080 SUPER", 3.2), ("RTX 2080", 3.0), ("RTX 2070 SUPER", 2.8), ("RTX 2070", 2.5), ("RTX 2060 SUPER", 2.3), ("RTX 2060", 2.0),
    ("GTX 1080 TI", 2.7), ("GTX 1080", 2.1), ("GTX 1070 TI", 1.9), ("GTX 1070", 1.7), ("GTX 1060", 1.0), ("GTX 1050 TI", 0.65), ("GTX 1050", 0.5),
    ("GTX 970", 1.0), ("GTX 960", 0.65), ("GTX 750 TI", 0.35),
    ("GTX 1660 TI", 1.5), ("GTX 1660 SUPER", 1.45), ("GTX 1660", 1.3), ("GTX 1650", 0.8),
    ("RX 9070 XT", 6.7), ("RX 9070", 6.0), ("RX 9060 XT", 3.8),
    ("RX 7900 XTX", 7.2), ("RX 7900 XT", 6.2), ("RX 7900 GRE", 5.5), ("RX 7800 XT", 5.0), ("RX 7700 XT", 4.2), ("RX 7600 XT", 2.7), ("RX 7600", 2.5),
    ("RX 6950 XT", 5.8), ("RX 6900 XT", 5.5), ("RX 6800 XT", 5.1), ("RX 6800", 4.5), ("RX 6750 XT", 3.7), ("RX 6700 XT", 3.5), ("RX 6650 XT", 2.7), ("RX 6600 XT", 2.5), ("RX 6600", 2.2), ("RX 6500 XT", 0.8),
    ("RX 5700 XT", 2.5), ("RX 5700", 2.2), ("RX 5600 XT", 1.9), ("RX 580", 1.1), ("RX 570", 0.95), ("RX 480", 1.0), ("RX 470", 0.85),
    ("ARC B580", 2.9), ("ARC B570", 2.5), ("ARC A770", 2.4), ("ARC A750", 2.2), ("ARC A580", 1.8), ("ARC A380", 0.6),
    ("RADEON 780M", 0.65), ("RADEON 680M", 0.5), ("IRIS XE", 0.35), ("UHD GRAPHICS", 0.18),
];

struct GpuRule {
    pattern: regex::Regex,
    score: f64,
}

static GPU_RULES: LazyLock<Vec<GpuRule>> = LazyLock::new(|| {
    let mut entries: Vec<(&str, f64)> = GPU_WEIGHTS.to_vec();
    entries.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    entries
        .into_iter()
        .map(|(name, score)| GpuRule {
            pattern: regex::Regex::new(&format!("(?:^| ){name}(?: |$)")).unwrap(),
            score,
        })
        .collect()
});

static NORM_STRIP: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"GEFORCE|NVIDIA|AMD|INTEL|\(R\)|\(TM\)").unwrap());
static NORM_NONALNUM: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"[^A-Z0-9]+").unwrap());
static NORM_SERIES: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(RTX|GTX|RX|RYZEN)\s*(\d)").unwrap());
static NORM_SUFFIX: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(\d)(TI|SUPER)\b").unwrap());
static INTEL_CPU: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?:CORE )?I([3579]) ?(\d{4,5})").unwrap());
static RYZEN_CPU: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"RYZEN ([3579]) (\d{4})").unwrap());
static MOBILE_CPU: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\d[UHY]\b").unwrap());
static INTEGRATED_GPU: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"INTEGRATED|UHD|IRIS|VEGA|RADEON.*GRAPHICS").unwrap());
static GB_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?i)(\d+(?:[.,]\d+)?)\s*(GB|MB|TB)\b").unwrap());

fn normalize_hw(value: &str) -> String {
    let upper = value.to_ascii_uppercase();
    let a = NORM_STRIP.replace_all(&upper, "");
    let b = NORM_NONALNUM.replace_all(&a, " ");
    let c = NORM_SERIES.replace_all(&b, "$1 $2");
    let d = NORM_SUFFIX.replace_all(&c, "$1 $2");
    d.trim().to_owned()
}

fn gpu_score(value: &str) -> (f64, bool) {
    let text = normalize_hw(value);
    for rule in GPU_RULES.iter() {
        if rule.pattern.is_match(&text) {
            let mobile = text.contains("LAPTOP") || text.contains("MOBILE") || text.contains("MAX Q");
            return (rule.score * if mobile { 0.72 } else { 1.0 }, true);
        }
    }
    let score = if INTEGRATED_GPU.is_match(&text) { 0.25 } else { 1.0 };
    (score, false)
}

fn cpu_score(value: &str) -> (f64, bool) {
    let text = normalize_hw(value);
    if let Some(caps) = INTEL_CPU.captures(&text) {
        let tier: f64 = caps[1].parse().unwrap_or(5.0);
        let model = &caps[2];
        let gen_len = if model.len() == 5 { 2 } else { 1 };
        let generation: f64 = model[..gen_len].parse().unwrap_or(8.0);
        let base = (0.7 + generation * 0.1 + (tier - 3.0) * 0.13).max(0.4);
        let mult = if MOBILE_CPU.is_match(&text) { 0.8 } else { 1.0 };
        return (base * mult, true);
    }
    if let Some(caps) = RYZEN_CPU.captures(&text) {
        let tier: f64 = caps[1].parse().unwrap_or(5.0);
        let series: f64 = caps[2][..1].parse().unwrap_or(5.0);
        return (0.7 + series * 0.2 + (tier - 3.0) * 0.1, true);
    }
    if text.contains("CORE ULTRA") {
        return (2.3, true);
    }
    let fallback = if text.contains("CELERON") || text.contains("PENTIUM") || text.contains("ATHLON") {
        0.6
    } else {
        1.6
    };
    (fallback, false)
}

fn parse_gb(value: &str) -> Option<f64> {
    let caps = GB_RE.captures(value)?;
    let num: f64 = caps[1].replace(',', ".").parse().ok()?;
    let scale = match caps[2].to_ascii_uppercase().as_str() {
        "GB" => 1.0,
        "MB" => 1.0 / 1024.0,
        "TB" => 1024.0,
        _ => return None,
    };
    Some(num * scale)
}

fn reference_for(title: &str) -> Option<&'static PublisherProfile> {
    let clean = title.replace(['®', '™'], "");
    let low = clean.trim().to_ascii_lowercase();
    for p in PROFILES {
        let matched = match p.match_kind {
            "cyberpunk2077" => low == "cyberpunk 2077" || low.starts_with("cyberpunk 2077 ") || low.starts_with("cyberpunk 2077:") || low.starts_with("cyberpunk 2077-"),
            "ghost-tsushima" => low.starts_with("ghost of tsushima"),
            "ac-mirage" => low.starts_with("assassins creed mirage") || low.starts_with("assassin's creed mirage") || low.starts_with("assassin’s creed mirage"),
            _ => false,
        };
        if matched {
            return Some(p);
        }
    }
    None
}

pub fn reference_url(title: &str) -> Option<&'static str> {
    reference_for(title).map(|p| p.url)
}

struct Workload {
    gpu: f64,
    cpu: f64,
    ram: f64,
    basis: &'static str,
    uncertainty: f64,
}

fn req_value<'a>(requirements: Option<&'a Value>, section: &str, key: &str) -> &'a str {
    requirements
        .and_then(|r| r[section].as_array())
        .and_then(|arr| arr.iter().find(|item| item["key"] == key))
        .and_then(|item| item["required"].as_str())
        .unwrap_or("")
}

fn infer_workload(title: &str, requirements: Option<&Value>) -> Workload {
    let rec_gpu = req_value(requirements, "recommended", "gpu");
    let rec_cpu = req_value(requirements, "recommended", "cpu");
    let rec_ram = req_value(requirements, "recommended", "ram");
    let (g_score, g_matched) = gpu_score(rec_gpu);
    let (c_score, _) = cpu_score(rec_cpu);
    let low = title.to_ascii_lowercase();
    let is_vr = low.contains("vrchat") || regex::Regex::new(r"\bvr\b").unwrap().is_match(&low);

    if !rec_gpu.is_empty() && g_matched {
        return Workload {
            gpu: g_score,
            cpu: if !rec_cpu.is_empty() { c_score } else { 1.7 },
            ram: parse_gb(rec_ram).map(|v| v.max(4.0)).unwrap_or(16.0),
            basis: "Published recommended hardware",
            uncertainty: if is_vr { 0.75 } else { 0.5 },
        };
    }
    if ["geometry dash", "stardew", "terraria", "undertale", "among us", "balatro"]
        .iter()
        .any(|k| low.contains(k))
    {
        return Workload {
            gpu: 0.3,
            cpu: 0.7,
            ram: 4.0,
            basis: "Lightweight game profile",
            uncertainty: 0.6,
        };
    }
    if ["valorant", "counter-strike", "counter strike", "rocket league", "league of legends", "dota 2"]
        .iter()
        .any(|k| low.contains(k))
    {
        return Workload {
            gpu: 0.9,
            cpu: 1.2,
            ram: 8.0,
            basis: "Competitive game profile",
            uncertainty: 0.55,
        };
    }
    if low.contains("vrchat") || low.contains("steamvr") || is_vr {
        return Workload {
            gpu: 2.4,
            cpu: 2.3,
            ram: 16.0,
            basis: "VR workload profile; desktop-resolution approximation",
            uncertainty: 0.75,
        };
    }
    if low.contains("minecraft") || low.contains("roblox") {
        return Workload {
            gpu: 0.8,
            cpu: 1.6,
            ram: 8.0,
            basis: "Unmodified sandbox game profile",
            uncertainty: 0.7,
        };
    }
    Workload {
        gpu: 2.4,
        cpu: 1.8,
        ram: 16.0,
        basis: "Generic 3D game profile; requirements unavailable or unrecognized",
        uncertainty: 0.75,
    }
}

#[derive(Clone)]
struct Cell {
    preset: &'static str,
    estimated: bool,
    low: i64,
    high: i64,
    confidence: &'static str,
    basis: &'static str,
}

pub fn estimate(game: &Value, pc: &Value, requirements: Option<&Value>) -> Value {
    let title = game["title"].as_str().unwrap_or("");
    let mut cards: Vec<(String, f64, bool)> = pc["gpu"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|name| {
            let (s, m) = gpu_score(name);
            (name.to_owned(), s, m)
        })
        .collect();
    cards.sort_by(|a, b| b.1.total_cmp(&a.1));
    let gpu = cards.first().cloned();
    let cpu_name = pc["cpu"].as_str().unwrap_or("");
    let (cpu_val, cpu_matched) = cpu_score(cpu_name);
    let ram_gb = pc["ramGB"].as_f64().unwrap_or(0.0);
    let usable = gpu.is_some() && !cpu_name.is_empty() && ram_gb.is_finite() && ram_gb > 0.0;
    let unsupported = requirements.is_some_and(|r| r["windows"] == false);

    let profile = infer_workload(title, requirements);
    let reference = reference_for(title);

    let anchor_dist = |a: &Anchor, r: &Resolution, p: &Preset| -> f64 {
        let ar = RESOLUTIONS.iter().find(|x| x.id == a.resolution).unwrap();
        let ap = PRESETS.iter().find(|x| x.id == a.preset).unwrap();
        ((r.width * r.height) / (ar.width * ar.height)).ln().abs()
            + 0.9 * (p.cost / ap.cost).ln().abs()
    };

    let mut grid: Vec<Vec<Cell>> = RESOLUTIONS
        .iter()
        .map(|r| {
            PRESETS
                .iter()
                .map(|p| {
                    if !usable || unsupported {
                        return Cell {
                            preset: p.id,
                            estimated: false,
                            low: 0,
                            high: 0,
                            confidence: "",
                            basis: "",
                        };
                    }
                    let (gpu_name_s, gpu_val, gpu_matched) = gpu.as_ref().unwrap();
                    let _ = gpu_name_s;
                    let (center, width, basis, conf) = if let Some(ref_prof) = reference {
                        let anchor = ref_prof
                            .anchors
                            .iter()
                            .min_by(|a, b| anchor_dist(a, r, p).total_cmp(&anchor_dist(b, r, p)))
                            .unwrap();
                        let ar = RESOLUTIONS.iter().find(|x| x.id == anchor.resolution).unwrap();
                        let ap = PRESETS.iter().find(|x| x.id == anchor.preset).unwrap();
                        let (ag_score, _) = gpu_score(anchor.gpu);
                        let (ac_score, _) = cpu_score(anchor.cpu);
                        let gpu_ratio = gpu_val / ag_score;
                        let cpu_ratio = cpu_val / ac_score;
                        let pixel_ratio = (r.width * r.height) / (ar.width * ar.height);
                        let work = pixel_ratio.powf(0.9) * (p.cost / ap.cost);
                        let memory = (ram_gb / anchor.ram).min(1.0);
                        let fixed = ref_prof.cpu_share / cpu_ratio.powf(0.65);
                        let render = (1.0 - ref_prof.cpu_share) * work / gpu_ratio.powf(0.85);
                        let center = anchor.fps / (fixed + render) * memory;
                        let width = (0.3
                            + gpu_ratio.log2().abs() * 0.05
                            + cpu_ratio.log2().abs() * 0.06
                            + anchor_dist(anchor, r, p) * 0.03
                            + if !*gpu_matched || !cpu_matched { 0.15 } else { 0.0 })
                        .min(0.75);
                        (center, width, "publisher-model", "Low")
                    } else {
                        let pixels = (r.width * r.height) / (1920.0 * 1080.0);
                        let memory = (ram_gb / profile.ram).min(1.0);
                        let gpu_limit =
                            60.0 * (gpu_val / profile.gpu).powf(0.85) / (pixels.powf(0.85) * p.cost);
                        let cpu_limit = 100.0 * (cpu_val / profile.cpu).powf(0.65);
                        let center = gpu_limit.min(cpu_limit) * memory;
                        let width = (profile.uncertainty
                            + if !*gpu_matched { 0.1 } else { 0.0 }
                            + if !cpu_matched { 0.1 } else { 0.0 })
                        .min(0.85);
                        (center, width, "fallback", "Very low")
                    };
                    let low = (((center * (1.0 - width)) / 5.0).floor() * 5.0).max(1.0) as i64;
                    let high = (((center * (1.0 + width)) / 5.0).ceil() * 5.0)
                        .max((low + 1) as f64) as i64;
                    Cell {
                        preset: p.id,
                        estimated: true,
                        low,
                        high,
                        confidence: conf,
                        basis,
                    }
                })
                .collect()
        })
        .collect();

    // Prevent independently chosen reference tiers from implying higher FPS at a harder setting.
    for i in (0..RESOLUTIONS.len()).rev() {
        for j in (0..PRESETS.len()).rev() {
            if !grid[i][j].estimated {
                continue;
            }
            if i + 1 < RESOLUTIONS.len() && grid[i + 1][j].estimated {
                grid[i][j].low = grid[i][j].low.max(grid[i + 1][j].low);
                grid[i][j].high = grid[i][j].high.max(grid[i + 1][j].high);
            }
            if j + 1 < PRESETS.len() && grid[i][j + 1].estimated {
                grid[i][j].low = grid[i][j].low.max(grid[i][j + 1].low);
                grid[i][j].high = grid[i][j].high.max(grid[i][j + 1].high);
            }
        }
    }

    let rows: Vec<Value> = RESOLUTIONS
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let cells: Vec<Value> = grid[i]
                .iter()
                .map(|c| {
                    if !c.estimated {
                        json!({ "preset": c.preset, "kind": "unavailable" })
                    } else {
                        json!({
                            "preset": c.preset,
                            "kind": "estimated",
                            "low": c.low,
                            "high": c.high,
                            "confidence": c.confidence,
                            "basis": c.basis,
                        })
                    }
                })
                .collect();
            json!({
                "resolution": r.id,
                "width": r.width as i64,
                "height": r.height as i64,
                "cells": cells,
            })
        })
        .collect();

    let status = if unsupported {
        "platform-unsupported"
    } else if usable {
        "hardware-estimate"
    } else {
        "hardware-unavailable"
    };
    let basis = if unsupported {
        "No Windows version is listed"
    } else if reference.is_some() {
        "Publisher FPS targets + hardware model"
    } else {
        profile.basis
    };
    let caveat = if reference.is_some() {
        "Uses publisher FPS targets and nearby settings, scaled with approximate hardware weights and CPU/GPU frame-time costs. These are modeled ranges, not measurements on your PC."
    } else {
        "Fallback heuristic: recommended hardware is assumed to target 60 FPS at 1080p High. No game-specific FPS reference is available; treat this as a very rough guide."
    };
    let ref_val = reference.map(|r| {
        json!({
            "name": r.name,
            "source": r.source,
            "url": r.url,
            "checkedAt": "2026-10-19",
        })
    });
    let generated_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    json!({
        "rows": rows,
        "status": status,
        "basis": basis,
        "confidence": if reference.is_some() { "Low" } else { "Very low" },
        "reference": ref_val,
        "gpu": gpu.map(|g| g.0).unwrap_or_default(),
        "cpu": cpu_name,
        "ramGB": pc["ramGB"],
        "generatedAt": generated_at,
        "assumptions": format!(
            "Modeled estimates, not benchmark results. {} Native rendering; ray tracing, upscaling, and frame generation off. Fastest detected GPU assumed. Engine caps, mods, VR headset resolution, laptop power, scenes, and drivers may change actual FPS substantially.",
            caveat
        ),
    })
}

pub fn hardware_estimate(
    game: &Value,
    smoke: bool,
    offline: bool,
    drives: Option<&[Value]>,
) -> Result<Value, String> {
    if game["kind"] != "game" {
        return Err("Choose a game to estimate.".into());
    }
    let pc = system_info::snapshot(smoke, drives);
    let app_id: Option<u32> = game["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|copy| copy["source"] == "Steam" || copy["equivalentSteamId"].is_string())
        .and_then(|copy| {
            if copy["source"] == "Steam" {
                copy["appId"].as_str()
            } else {
                copy["equivalentSteamId"].as_str()
            }
        })
        .and_then(|id| id.parse().ok());
    let reqs = if !offline && !smoke && let Some(id) = app_id {
        crate::public_services::store_app(id)
            .ok()
            .map(|data| crate::public_services::requirements(&data, pc.clone()))
    } else {
        None
    };
    Ok(estimate(game, &pc, reqs.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyberpunk_uses_publisher_reference_and_keeps_monotonic_bounds() {
        let game = json!({ "title": "Cyberpunk 2077", "kind": "game", "versions": [] });
        let pc = json!({
            "cpu": "AMD Ryzen 7 7800X3D",
            "gpu": ["NVIDIA GeForce RTX 4070"],
            "ramGB": 32.0
        });
        let est = estimate(&game, &pc, None);
        assert_eq!(est["status"], "hardware-estimate");
        assert_eq!(est["basis"], "Publisher FPS targets + hardware model");
        assert_eq!(est["confidence"], "Low");
        let rows = est["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        // 1080p Low low-bound >= 4K Ultra low-bound
        let low_1080 = rows[1]["cells"][0]["low"].as_i64().unwrap();
        let ultra_4k = rows[3]["cells"][3]["low"].as_i64().unwrap();
        assert!(low_1080 >= ultra_4k);
    }

    #[test]
    fn unavailable_hardware_returns_unavailable_cells() {
        let game = json!({ "title": "Portal 2", "kind": "game", "versions": [] });
        let pc = json!({ "cpu": "", "gpu": [], "ramGB": 0 });
        let est = estimate(&game, &pc, None);
        assert_eq!(est["status"], "hardware-unavailable");
        assert_eq!(est["rows"][0]["cells"][0]["kind"], "unavailable");
    }
}
