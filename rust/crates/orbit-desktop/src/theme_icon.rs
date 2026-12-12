//! Theme-matched and independent application icon generator and Windows shell/shortcut sync.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IconPalette {
    pub background: [u8; 3],
    pub ring: [u8; 3],
    pub orbit: [u8; 3],
    pub dot: [u8; 3],
}

impl IconPalette {
    pub fn cache_key(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.background);
        hasher.update(self.ring);
        hasher.update(self.orbit);
        hasher.update(self.dot);
        format!("{:x}", hasher.finalize())[..20].to_string()
    }
}

#[derive(Clone, Copy)]
struct ThemeDef {
    id: &'static str,
    background: &'static str,
    surface: &'static str,
    text: &'static str,
    accent: &'static str,
    warm: &'static str,
    secondary: &'static str,
}

const BUILTIN_THEMES: &[ThemeDef] = &[
    ThemeDef { id: "orbit", background: "#10141b", surface: "#19212c", text: "#eef4fc", accent: "#8cc5ff", warm: "#edc48c", secondary: "#b6b2f2" },
    ThemeDef { id: "dark", background: "#090909", surface: "#171717", text: "#eeeeee", accent: "#b9c0cc", warm: "#d0baa0", secondary: "#b8b6cb" },
    ThemeDef { id: "midnight", background: "#0b1220", surface: "#151f32", text: "#edf3ff", accent: "#8baeff", warm: "#f1c499", secondary: "#a9a2f0" },
    ThemeDef { id: "ocean", background: "#081a20", surface: "#112b35", text: "#e7f8fb", accent: "#6fdce4", warm: "#f5d29b", secondary: "#89bbf2" },
    ThemeDef { id: "evergreen", background: "#0e1915", surface: "#192c23", text: "#edf7ef", accent: "#95d5a3", warm: "#ecc499", secondary: "#b8b5e8" },
    ThemeDef { id: "rose", background: "#1d101c", surface: "#301e2e", text: "#fceef9", accent: "#f3a8d3", warm: "#f3c5a3", secondary: "#c1b8f2" },
    ThemeDef { id: "ember", background: "#1c1210", surface: "#30211b", text: "#fff2e9", accent: "#ffb18b", warm: "#f3d18f", secondary: "#a8cbdc" },
    ThemeDef { id: "sunflower", background: "#19180e", surface: "#2a291b", text: "#faf6e8", accent: "#ead78c", warm: "#f4b08b", secondary: "#a5cadb" },
    ThemeDef { id: "plum", background: "#180e23", surface: "#291c39", text: "#f7ecff", accent: "#cf9df3", warm: "#f1bfaa", secondary: "#9cbdf1" },
    ThemeDef { id: "glacier", background: "#0e171f", surface: "#1b2936", text: "#ecf5ff", accent: "#b4d9f3", warm: "#ead0b7", secondary: "#b6b7f0" },
    ThemeDef { id: "graphite", background: "#141414", surface: "#252525", text: "#f1f1f1", accent: "#d1d1d1", warm: "#e4c3a9", secondary: "#b3c6dd" },
    ThemeDef { id: "latte", background: "#f3eadf", surface: "#fffbf5", text: "#3d2b25", accent: "#946548", warm: "#9b6741", secondary: "#6e719c" },
    ThemeDef { id: "cloud", background: "#eef1f9", surface: "#ffffff", text: "#23314c", accent: "#617ac4", warm: "#99683e", secondary: "#7d68ad" },
    ThemeDef { id: "candy", background: "#f7eaf3", surface: "#fff8fd", text: "#48283e", accent: "#a84f90", warm: "#a16a41", secondary: "#6d6eb8" },
    ThemeDef { id: "peach", background: "#fff0e7", surface: "#fffbf6", text: "#4c3029", accent: "#b76543", warm: "#a47a30", secondary: "#7f6eac" },
];

fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let hex = s.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    [
        (a[0] as f64 * (1.0 - t) + b[0] as f64 * t).round().clamp(0.0, 255.0) as u8,
        (a[1] as f64 * (1.0 - t) + b[1] as f64 * t).round().clamp(0.0, 255.0) as u8,
        (a[2] as f64 * (1.0 - t) + b[2] as f64 * t).round().clamp(0.0, 255.0) as u8,
    ]
}

fn rel_luminance(c: [u8; 3]) -> f64 {
    let ch = |v: u8| {
        let s = v as f64 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(c[0]) + 0.7152 * ch(c[1]) + 0.0722 * ch(c[2])
}

fn contrast_ratio(a: [u8; 3], b: [u8; 3]) -> f64 {
    let x = rel_luminance(a);
    let y = rel_luminance(b);
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(crate) struct ResolvedThemeColors {
    pub background: [u8; 3],
    pub surface: [u8; 3],
    pub text: [u8; 3],
    pub accent: [u8; 3],
    pub warm: [u8; 3],
    pub secondary: [u8; 3],
}

fn resolve_theme_obj(theme: &Value, super_dark: bool) -> Option<ResolvedThemeColors> {
    let colors = theme.get("colors")?;
    let mut bg = parse_hex(colors["background"].as_str()?)?;
    let mut surface = parse_hex(colors["surface"].as_str()?)?;
    let mut text = parse_hex(colors["text"].as_str()?)?;
    let mut accent = parse_hex(colors["accent"].as_str()?)?;
    let mut warm = parse_hex(colors["warm"].as_str()?)?;
    let mut secondary = parse_hex(colors["secondary"].as_str()?)?;

    if theme["id"].as_str() == Some("dark") && super_dark {
        bg = [0, 0, 0];
        surface = [7, 7, 7];
        accent = [0x92, 0x92, 0x92];
        secondary = [0x99, 0x99, 0x99];
        warm = [0xaa, 0xa4, 0x9c];
    }

    if let Some(image) = theme.get("image").filter(|v| v.is_object()) {
        if image["mode"].as_str() == Some("auto") {
            if let Some(img_acc) = image["accent"].as_str().and_then(parse_hex) {
                let target = if rel_luminance(surface) > 0.4 { [0, 0, 0] } else { [255, 255, 255] };
                accent = img_acc;
                for step in 0..=10 {
                    let candidate = mix_rgb(img_acc, target, step as f64 / 10.0);
                    if contrast_ratio(candidate, surface) >= 3.0 {
                        accent = candidate;
                        break;
                    }
                }
            }
        }
        let lo = accent[0].min(accent[1]).min(accent[2]);
        let hi = accent[0].max(accent[1]).max(accent[2]);
        let hue = if hi - lo < 12 {
            accent
        } else {
            let span = (hi - lo) as f64;
            [
                (40.0 + (accent[0] - lo) as f64 / span * 215.0).round() as u8,
                (40.0 + (accent[1] - lo) as f64 / span * 215.0).round() as u8,
                (40.0 + (accent[2] - lo) as f64 / span * 215.0).round() as u8,
            ]
        };
        let light = rel_luminance(bg) > 0.4;
        let neutral = if light { [255, 255, 255] } else { [0, 0, 0] };
        bg = mix_rgb(neutral, hue, if light { 0.07 } else { 0.11 });
        surface = mix_rgb(neutral, hue, if light { 0.13 } else { 0.21 });
        text = mix_rgb(if light { [16, 16, 16] } else { [255, 255, 255] }, hue, 0.06);
        if image["mode"].as_str() == Some("auto") && contrast_ratio(accent, surface) < 3.0 {
            for step in 1..=10 {
                let cand = mix_rgb(accent, if light { [0, 0, 0] } else { [255, 255, 255] }, step as f64 / 10.0);
                if contrast_ratio(cand, surface) >= 3.0 {
                    accent = cand;
                    break;
                }
            }
        }
        secondary = mix_rgb(accent, text, 0.18);
    }

    Some(ResolvedThemeColors { background: bg, surface, text, accent, warm, secondary })
}

fn palette_from_colors(c: ResolvedThemeColors) -> IconPalette {
    let orbit = if contrast_ratio(c.secondary, c.background) >= 3.0 {
        c.secondary
    } else {
        c.text
    };
    IconPalette {
        background: c.background,
        ring: c.accent,
        orbit,
        dot: c.warm,
    }
}

fn hex_rgb(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

pub(crate) fn resolved_interface_theme(values: &Value) -> ResolvedThemeColors {
    let super_dark = values["orbit-super-dark"].as_str() == Some("on");
    let saved_themes: Value = values["orbit-themes-v1"]
        .as_str()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null);
    let active_id = saved_themes["active"].as_str().unwrap_or("orbit");

    if let Some(def) = BUILTIN_THEMES.iter().find(|t| t.id == active_id) {
        let synthetic = serde_json::json!({
            "id": def.id,
            "colors": {
                "background": def.background,
                "surface": def.surface,
                "text": def.text,
                "accent": def.accent,
                "warm": def.warm,
                "secondary": def.secondary
            }
        });
        if let Some(resolved) = resolve_theme_obj(&synthetic, super_dark) {
            return resolved;
        }
    }

    if let Some(custom_list) = saved_themes["custom"].as_array() {
        for item in custom_list.iter().take(24) {
            if item["id"].as_str() == Some(active_id) {
                if let Some(resolved) = resolve_theme_obj(item, super_dark) {
                    return resolved;
                }
            }
        }
    }

    let fallback = BUILTIN_THEMES[0];
    let default_colors = ResolvedThemeColors {
        background: parse_hex(fallback.background).unwrap_or([0x10, 0x14, 0x1b]),
        surface: parse_hex(fallback.surface).unwrap_or([0x19, 0x21, 0x2c]),
        text: parse_hex(fallback.text).unwrap_or([0xee, 0xf4, 0xfc]),
        accent: parse_hex(fallback.accent).unwrap_or([0x8c, 0xc5, 0xff]),
        warm: parse_hex(fallback.warm).unwrap_or([0xed, 0xc4, 0x8c]),
        secondary: parse_hex(fallback.secondary).unwrap_or([0xb6, 0xb2, 0xf2]),
    };
    if super_dark && active_id == "dark" {
        return ResolvedThemeColors {
            background: [0, 0, 0],
            surface: [7, 7, 7],
            accent: [0x92, 0x92, 0x92],
            secondary: [0x99, 0x99, 0x99],
            warm: [0xaa, 0xa4, 0x9c],
            ..default_colors
        };
    }
    default_colors
}

pub(crate) fn tray_menu_colors(values: &Value) -> Value {
    let c = resolved_interface_theme(values);
    let light = contrast_ratio(c.text, [0, 0, 0]) < contrast_ratio(c.text, [255, 255, 255]);
    serde_json::json!({
        "colors": {
            "surface": hex_rgb(c.surface),
            "text": hex_rgb(c.text),
            "accent": hex_rgb(c.accent),
        },
        "light": light
    })
}

pub(crate) fn palette_from_values(values: &Value) -> IconPalette {
    // 1. Independent custom icon choice saved under orbit-app-icon-v1
    if let Some(raw_choice) = values["orbit-app-icon-v1"].as_str() {
        if let Ok(choice) = serde_json::from_str::<Value>(raw_choice) {
            if choice["mode"].as_str() == Some("separate") {
                if let Some(colors) = choice.get("colors").filter(|v| v.is_object()) {
                    if let (Some(bg), Some(text), Some(accent), Some(warm), Some(secondary)) = (
                        colors["background"].as_str().and_then(parse_hex),
                        colors["text"].as_str().and_then(parse_hex),
                        colors["accent"].as_str().and_then(parse_hex),
                        colors["warm"].as_str().and_then(parse_hex),
                        colors["secondary"].as_str().and_then(parse_hex),
                    ) {
                        return palette_from_colors(ResolvedThemeColors {
                            background: bg,
                            surface: colors["surface"].as_str().and_then(parse_hex).unwrap_or(bg),
                            text,
                            accent,
                            warm,
                            secondary,
                        });
                    }
                }
            }
        }
    }

    // 2. Active interface theme from orbit-themes-v1 (or built-in orbit fallback)
    palette_from_colors(resolved_interface_theme(values))
}

fn sdf_rounded_box(px: f64, py: f64, half: f64, radius: f64) -> f64 {
    let qx = px.abs() - half + radius;
    let qy = py.abs() - half + radius;
    let out_x = qx.max(0.0);
    let out_y = qy.max(0.0);
    (out_x * out_x + out_y * out_y).sqrt() + qx.max(qy).min(0.0) - radius
}

fn blend_over(dst: [f64; 4], src: [u8; 3], cov: f64) -> [f64; 4] {
    if cov <= 0.0 {
        return dst;
    }
    let sa = cov.clamp(0.0, 1.0);
    let sr = src[0] as f64 / 255.0;
    let sg = src[1] as f64 / 255.0;
    let sb = src[2] as f64 / 255.0;
    let out_a = sa + dst[3] * (1.0 - sa);
    if out_a <= 1e-9 {
        return [0.0; 4];
    }
    [
        (sr * sa + dst[0] * dst[3] * (1.0 - sa)) / out_a,
        (sg * sa + dst[1] * dst[3] * (1.0 - sa)) / out_a,
        (sb * sa + dst[2] * dst[3] * (1.0 - sa)) / out_a,
        out_a,
    ]
}

fn coverage(signed_distance: f64, aa_half: f64) -> f64 {
    (0.5 - signed_distance / (2.0 * aa_half)).clamp(0.0, 1.0)
}

/// Renders Orbit's rounded square + concentric ring + -28deg orbit ellipse + satellite dot as RGBA.
pub(crate) fn render_rgba(palette: &IconPalette, size: u32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    let scale = 256.0 / size as f64;
    let aa = (0.55 * scale).max(0.35);
    let angle = (-28.0_f64).to_radians();
    let (sin_a, cos_a) = angle.sin_cos();

    // 4x4 subpixel AA grid keeps 16px and 24px icons sharp without jagged edges.
    let sub = 4;
    let inv_sub = 1.0 / sub as f64;
    let inv_total = 1.0 / (sub * sub) as f64;

    for y in 0..size {
        for x in 0..size {
            let mut accum = [0.0_f64; 4];
            for sy in 0..sub {
                for sx in 0..sub {
                    let vx = (x as f64 + (sx as f64 + 0.5) * inv_sub) * scale;
                    let vy = (y as f64 + (sy as f64 + 0.5) * inv_sub) * scale;

                    // 1. Rounded square background (256x256, rx=54)
                    let d_box = sdf_rounded_box(vx - 128.0, vy - 128.0, 128.0, 54.0);
                    let mut px = blend_over([0.0; 4], palette.background, coverage(d_box, aa));

                    // 2. Center ring (cx=128, cy=128, r=73, stroke=12 -> half=6)
                    let dist_c = ((vx - 128.0).powi(2) + (vy - 128.0).powi(2)).sqrt();
                    let d_ring = (dist_c - 73.0).abs() - 6.0;
                    px = blend_over(px, palette.ring, coverage(d_ring, aa));

                    // 3. Tilted orbit ellipse (rx=115, ry=36, rot=-28deg, stroke=7 -> half=3.5)
                    let dx = vx - 128.0;
                    let dy = vy - 128.0;
                    let ex = dx * cos_a + dy * sin_a;
                    let ey = -dx * sin_a + dy * cos_a;
                    let rx = 115.0_f64;
                    let ry = 36.0_f64;
                    let f = (ex / rx).powi(2) + (ey / ry).powi(2) - 1.0;
                    let gx = 2.0 * ex / (rx * rx);
                    let gy = 2.0 * ey / (ry * ry);
                    let grad = (gx * gx + gy * gy).sqrt().max(1e-6);
                    let d_ellipse = (f / grad).abs() - 3.5;
                    px = blend_over(px, palette.orbit, coverage(d_ellipse, aa));

                    // 4. Satellite dot (cx=190, cy=37, r=14)
                    let d_dot = ((vx - 190.0).powi(2) + (vy - 37.0).powi(2)).sqrt() - 14.0;
                    px = blend_over(px, palette.dot, coverage(d_dot, aa));

                    // Accumulate premultiplied
                    accum[0] += px[0] * px[3];
                    accum[1] += px[1] * px[3];
                    accum[2] += px[2] * px[3];
                    accum[3] += px[3];
                }
            }
            let a = (accum[3] * inv_total).clamp(0.0, 1.0);
            let idx = ((y * size + x) * 4) as usize;
            if a > 1e-6 {
                out[idx] = ((accum[0] * inv_total / a) * 255.0).round().clamp(0.0, 255.0) as u8;
                out[idx + 1] = ((accum[1] * inv_total / a) * 255.0).round().clamp(0.0, 255.0) as u8;
                out[idx + 2] = ((accum[2] * inv_total / a) * 255.0).round().clamp(0.0, 255.0) as u8;
                out[idx + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Builds a multi-size Windows .ico (16, 24, 32, 48, 64, 128, 256) using 32-bit BGRA BMP DIB entries.
pub(crate) fn encode_ico(palette: &IconPalette) -> Vec<u8> {
    let sizes: &[u32] = &[16, 24, 32, 48, 64, 128, 256];
    let mut dibs: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());

    for &size in sizes {
        let rgba = render_rgba(palette, size);
        let mask_stride = ((size + 31) / 32) * 4;
        let pixel_bytes = (size * size * 4) as usize;
        let mask_bytes = (mask_stride * size) as usize;
        let mut dib = Vec::with_capacity(40 + pixel_bytes + mask_bytes);

        // BITMAPINFOHEADER (40 bytes)
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&(size as i32).to_le_bytes());
        dib.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // XOR + AND height
        dib.extend_from_slice(&1u16.to_le_bytes()); // planes
        dib.extend_from_slice(&32u16.to_le_bytes()); // bpp
        dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        dib.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
        dib.extend_from_slice(&0i32.to_le_bytes());
        dib.extend_from_slice(&0i32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());

        // Bottom-up BGRA rows
        for y in (0..size).rev() {
            for x in 0..size {
                let i = ((y * size + x) * 4) as usize;
                dib.push(rgba[i + 2]); // B
                dib.push(rgba[i + 1]); // G
                dib.push(rgba[i]);     // R
                dib.push(rgba[i + 3]); // A
            }
        }
        dib.resize(40 + pixel_bytes + mask_bytes, 0);
        dibs.push((size, dib));
    }

    let count = dibs.len() as u16;
    let header_len = 6 + (dibs.len() * 16);
    let total_len: usize = header_len + dibs.iter().map(|(_, b)| b.len()).sum::<usize>();
    let mut ico = Vec::with_capacity(total_len);

    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    ico.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_len as u32;
    for (size, dib) in &dibs {
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        ico.push(dim); // width
        ico.push(dim); // height
        ico.push(0);   // color count
        ico.push(0);   // reserved
        ico.extend_from_slice(&1u16.to_le_bytes());  // planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bpp
        ico.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += dib.len() as u32;
    }
    for (_, dib) in dibs {
        ico.extend_from_slice(&dib);
    }
    ico
}

/// Caches up to 4 theme-icon `.ico` files under `<profile_root>/theme-icons` and returns the active `.ico` path.
pub(crate) fn ensure_cached_ico(profile_root: &Path, palette: &IconPalette) -> Option<PathBuf> {
    let dir = profile_root.join("theme-icons");
    fs::create_dir_all(&dir).ok()?;
    let target = dir.join(format!("orbit-{}.ico", palette.cache_key()));
    if !target.is_file() {
        let ico = encode_ico(palette);
        let tmp = dir.join(format!("orbit-{}.tmp", palette.cache_key()));
        if fs::write(&tmp, &ico).is_ok() {
            let _ = fs::rename(&tmp, &target);
        } else {
            let _ = fs::remove_file(&tmp);
            return None;
        }
    }

    // Bound generated icons to 4 files; never delete non-generated files.
    if let Ok(entries) = fs::read_dir(&dir) {
        let mut cached: Vec<(std::time::SystemTime, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let name = path.file_name()?.to_str()?;
                if name.starts_with("orbit-") && name.ends_with(".ico") && path != target {
                    let modified = entry.metadata().ok()?.modified().ok()?;
                    Some((modified, path))
                } else {
                    None
                }
            })
            .collect();
        cached.sort_by_key(|(t, _)| *t);
        while cached.len() >= 4 {
            if let Some((_, old)) = cached.first().cloned() {
                cached.remove(0);
                let _ = fs::remove_file(old);
            }
        }
    }

    Some(target)
}

#[cfg(windows)]
pub(crate) fn set_process_app_user_model_id() {
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
    }
    let id: Vec<u16> = "Orbit.Desktop.App\0".encode_utf16().collect();
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
}

/// Apply the startup icon to shortcuts for this Orbit executable.
#[cfg(windows)]
pub(crate) fn update_orbit_shortcuts_icon(ico_path: &Path) {
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let mut dirs = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let roaming = PathBuf::from(appdata);
        dirs.push(roaming.join(r"Microsoft\Windows\Start Menu\Programs"));
        dirs.push(roaming.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let home = PathBuf::from(profile);
        dirs.push(home.join("Desktop"));
        dirs.push(home.join("OneDrive\\Desktop"));
    }

    let mut targets = Vec::new();
    for dir in dirs {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
                    && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                {
                    let lower = stem.to_ascii_lowercase();
                    if lower == "orbit" || lower.starts_with("orbit ") || lower.starts_with("orbit-rust") {
                        targets.push(path);
                    }
                }
            }
        }
    }
    if targets.is_empty() {
        return;
    }

    let payload = serde_json::json!({
        "shortcuts": targets.iter().filter_map(|p| p.to_str()).collect::<Vec<_>>(),
        "executable": executable,
        "icon": format!("{},0", ico_path.display()),
    });
    let script = r#"
$ErrorActionPreference = 'Stop'
[Console]::InputEncoding = [Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$inputData = [Console]::In.ReadToEnd() | ConvertFrom-Json
$shell = New-Object -ComObject WScript.Shell
foreach ($path in $inputData.shortcuts) {
  if (Test-Path -LiteralPath $path) {
    $sc = $shell.CreateShortcut($path)
    if ($sc.TargetPath -eq $inputData.executable -and -not $sc.Arguments -and $sc.IconLocation -ne $inputData.icon) {
      $sc.IconLocation = $inputData.icon
      $sc.Save()
      [Console]::WriteLine($path)
    }
  }
}
"#;
    use std::io::Write;
    use std::os::windows::{ffi::OsStrExt, process::CommandExt};
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_UPDATEITEM, SHCNF_PATHW};
    if let Ok(mut child) = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000)
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&serde_json::to_vec(&payload).unwrap_or_default());
        }
        if let Ok(result) = child.wait_with_output() {
            for updated in String::from_utf8_lossy(&result.stdout).lines() {
                let path = Path::new(updated);
                if targets.iter().any(|target| target == path) {
                    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
                    // Let Explorer refresh this link without changing its pin or app group.
                    unsafe {
                        SHChangeNotify(
                            SHCNE_UPDATEITEM as i32,
                            SHCNF_PATHW,
                            wide.as_ptr().cast(),
                            std::ptr::null(),
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_honors_theme_super_dark_and_separate_icon() {
        let ocean = serde_json::json!({
            "orbit-themes-v1": r#"{"active":"ocean","custom":[]}"#
        });
        let p_ocean = palette_from_values(&ocean);
        assert_eq!(p_ocean.background, [0x08, 0x1a, 0x20]);
        assert_eq!(p_ocean.ring, [0x6f, 0xdc, 0xe4]);

        let super_dark = serde_json::json!({
            "orbit-themes-v1": r#"{"active":"dark","custom":[]}"#,
            "orbit-super-dark": "on"
        });
        let p_sd = palette_from_values(&super_dark);
        assert_eq!(p_sd.background, [0, 0, 0]);
        assert_eq!(p_sd.ring, [0x92, 0x92, 0x92]);

        let separate = serde_json::json!({
            "orbit-themes-v1": r#"{"active":"ocean","custom":[]}"#,
            "orbit-app-icon-v1": r##"{"mode":"separate","themeId":"rose","colors":{"background":"#1d101c","surface":"#301e2e","text":"#fceef9","muted":"#c5a4bf","accent":"#f3a8d3","positive":"#bce4ca","warm":"#f3c5a3","secondary":"#c1b8f2"}}"##
        });
        let p_sep = palette_from_values(&separate);
        assert_eq!(p_sep.background, [0x1d, 0x10, 0x1c]);
        assert_eq!(p_sep.ring, [0xf3, 0xa8, 0xd3]);
    }

    #[test]
    fn renders_valid_multi_size_ico_and_evicts_old_cache() {
        let p = palette_from_values(&serde_json::json!({}));
        let ico = encode_ico(&p);
        assert_eq!(&ico[0..6], &[0, 0, 1, 0, 7, 0]);
        let rgba = render_rgba(&p, 32);
        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert_eq!(rgba[3], 0); // outer corner outside rounded rect is transparent

        let root = std::env::temp_dir().join(format!("orbit-theme-icon-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for i in 0..6u8 {
            let pal = IconPalette { background: [i, 10, 20], ring: [200, i, 255], orbit: [180, 180, 240], dot: [240, 200, 120] };
            ensure_cached_ico(&root, &pal).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        let count = fs::read_dir(root.join("theme-icons")).unwrap().count();
        assert!(count <= 4, "cache should remain bounded, got {count}");
        let _ = fs::remove_dir_all(&root);
    }
}
