use crate::config::{
    default_accent_color, default_background, default_font_size, default_opacity,
    default_separator, default_speed, default_text_color, BarConfig, RawBarConfig, SourceConfig,
    WindowLayer,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetFile {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub defaults: RawBarConfig,
    #[serde(default)]
    pub sources: Vec<SourceConfig>,
}

#[derive(Debug, Clone)]
pub struct PresetInfo {
    pub name: String,
    pub description: String,
}

/// Directorio `presets/` ubicado junto al archivo `config.toml`.
pub fn presets_dir(config_path: &Path) -> PathBuf {
    match config_path.parent() {
        Some(base) if !base.as_os_str().is_empty() => base.join("presets"),
        _ => PathBuf::from("presets"),
    }
}

/// Lista todos los presets disponibles (`presets/*.toml`) ordenados alfabéticamente.
pub fn list_available_presets(config_path: &Path) -> Vec<PresetInfo> {
    let dir = presets_dir(config_path);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut presets = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let fallback_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        if fallback_name.is_empty() {
            continue;
        }

        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(parsed) = toml::from_str::<PresetFile>(&raw) {
                let name = if parsed.name.trim().is_empty() {
                    fallback_name
                } else {
                    parsed.name.trim().to_string()
                };
                presets.push(PresetInfo {
                    name,
                    description: parsed.description,
                });
                continue;
            }
        }

        presets.push(PresetInfo {
            name: fallback_name,
            description: String::new(),
        });
    }

    presets.sort_by(|a, b| a.name.cmp(&b.name));
    presets
}

pub fn load_preset(config_path: &Path, preset_name: &str) -> Result<PresetFile, String> {
    let clean = preset_name.trim().trim_end_matches(".toml");
    let path = presets_dir(config_path).join(format!("{clean}.toml"));
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("No se encontró el preset '{}' en {}: {e}", clean, path.display()))?;
    toml::from_str::<PresetFile>(&raw)
        .map_err(|e| format!("Error de sintaxis en preset '{}': {e}", path.display()))
}

/// Expande todos los `RawBarConfig` de `config.toml`, fusionando los valores de cada preset
/// con las sobrescrituras que haya definido el usuario.
pub fn resolve_bars(config_path: &Path, raw_bars: &[RawBarConfig]) -> Vec<BarConfig> {
    let mut resolved = Vec::new();
    let mut seen_ids = HashSet::new();

    for raw in raw_bars {
        let preset_file = match raw.preset.as_deref() {
            Some(name) if !name.trim().is_empty() => match load_preset(config_path, name) {
                Ok(p) => Some(p),
                Err(err) => {
                    eprintln!("[Ollin] {err}");
                    None
                }
            },
            _ => None,
        };

        let def = preset_file.as_ref().map(|p| &p.defaults);

        let id = raw
            .id
            .clone()
            .or_else(|| def.and_then(|d| d.id.clone()))
            .or_else(|| raw.preset.clone())
            .unwrap_or_default()
            .trim()
            .to_string();

        if id.is_empty() || !seen_ids.insert(id.clone()) {
            continue;
        }

        let dock = raw.dock.or_else(|| def.and_then(|d| d.dock));
        let x = raw.x.or_else(|| def.and_then(|d| d.x));
        let y = raw.y.or_else(|| def.and_then(|d| d.y));
        let width = raw
            .width
            .or_else(|| def.and_then(|d| d.width))
            .map(|w| w.max(200.0));
        let height = raw
            .height
            .or_else(|| def.and_then(|d| d.height))
            .map(|h| h.max(12.0));

        let speed = raw
            .speed
            .or_else(|| def.and_then(|d| d.speed))
            .unwrap_or_else(default_speed)
            .clamp(5.0, 600.0);
        let opacity = raw
            .opacity
            .or_else(|| def.and_then(|d| d.opacity))
            .unwrap_or_else(default_opacity)
            .clamp(0.1, 1.0);
        let background = raw
            .background
            .clone()
            .or_else(|| def.and_then(|d| d.background.clone()))
            .unwrap_or_else(default_background);
        let text_color = raw
            .text_color
            .clone()
            .or_else(|| def.and_then(|d| d.text_color.clone()))
            .unwrap_or_else(default_text_color);
        let accent_color = raw
            .accent_color
            .clone()
            .or_else(|| def.and_then(|d| d.accent_color.clone()))
            .unwrap_or_else(default_accent_color);
        let font_size = raw
            .font_size
            .or_else(|| def.and_then(|d| d.font_size))
            .unwrap_or_else(default_font_size)
            .clamp(10, 72);
        let separator = raw
            .separator
            .clone()
            .or_else(|| def.and_then(|d| d.separator.clone()))
            .unwrap_or_else(default_separator);
        let layer = raw
            .layer
            .or_else(|| def.and_then(|d| d.layer))
            .unwrap_or(WindowLayer::Bottom);
        let always_on_top = raw
            .always_on_top
            .or_else(|| def.and_then(|d| d.always_on_top));
        let pause_on_hover = raw
            .pause_on_hover
            .or_else(|| def.and_then(|d| d.pause_on_hover));
        let langs = raw
            .langs
            .clone()
            .or_else(|| def.and_then(|d| d.langs.clone()))
            .unwrap_or_else(|| vec!["es".to_string()]);
        let auto_liturgical_color = raw
            .auto_liturgical_color
            .or_else(|| def.and_then(|d| d.auto_liturgical_color))
            .unwrap_or(false);
        let visible = raw
            .visible
            .or_else(|| def.and_then(|d| d.visible))
            .unwrap_or(true);
        let sticky = raw.sticky.or_else(|| def.and_then(|d| d.sticky));
        let sync_group = raw
            .sync_group
            .clone()
            .or_else(|| def.and_then(|d| d.sync_group.clone()))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let sources = if !raw.sources.is_empty() {
            raw.sources.clone()
        } else if let Some(ref pf) = preset_file {
            if !pf.sources.is_empty() {
                pf.sources.clone()
            } else {
                pf.defaults.sources.clone()
            }
        } else {
            Vec::new()
        };

        resolved.push(BarConfig {
            id,
            preset: raw.preset.clone(),
            dock,
            x,
            y,
            width,
            height,
            speed,
            opacity,
            background,
            text_color,
            accent_color,
            font_size,
            separator,
            layer,
            always_on_top,
            pause_on_hover,
            langs,
            auto_liturgical_color,
            visible,
            sticky,
            sync_group,
            sources,
        });
    }

    resolved
}
