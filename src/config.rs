use crate::presets::resolve_bars;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const DEFAULT_CONFIG_TOML: &str = r##"[general]
default_refresh_secs = 300
bar_gap = 1
pause_on_hover = false

# Opcional: define tu latitud/longitud para cálculos locales de amanecer, atardecer y altura de astros.
# [location]
# name = "Mi ciudad"
# lat = -16.50
# lon = -68.15

[[bars]]
preset = "astronomia"
"##;

/// Representación cruda de `config.toml` tal como la escribe el usuario (con referencias a `preset`).
/// Se mantiene en memoria para que al guardar cambios de posición (`dock`, `x`, `y`) los bloques
/// de presets sigan siendo compactos y legibles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawAppConfig {
    #[serde(default)]
    pub general: GeneralConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<LocationConfig>,
    #[serde(default)]
    pub bars: Vec<RawBarConfig>,
}

/// Configuración ya resuelta (con presets expandidos y valores validados).
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub location: Option<LocationConfig>,
    pub bars: Vec<BarConfig>,
    pub raw: RawAppConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocationConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneralConfig {
    #[serde(default = "default_refresh_secs")]
    pub default_refresh_secs: u64,
    /// Separación vertical en píxeles entre barras apiladas automáticamente.
    #[serde(default = "default_bar_gap")]
    pub bar_gap: f64,
    /// Si es `true`, pausar la barra al pasar el mouse por encima (`false` por defecto).
    #[serde(default)]
    pub pause_on_hover: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            default_refresh_secs: default_refresh_secs(),
            bar_gap: default_bar_gap(),
            pause_on_hover: false,
        }
    }
}

/// Nivel de profundidad de la barra respecto a otras ventanas del escritorio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WindowLayer {
    /// Permanece detrás de las demás ventanas (estilo widget de escritorio).
    #[default]
    Bottom,
    /// Comportamiento de ventana normal.
    Normal,
    /// Permanece siempre por encima de las demás ventanas.
    Top,
}

/// Borde o modo de acoplamiento de la barra en el escritorio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockEdge {
    /// Acoplada al bloque superior (debajo del panel superior, apilada sin huecos).
    Top,
    /// Acoplada al bloque inferior (encima del dock/panel inferior, apilada sin huecos).
    Bottom,
    /// Posición libre en el escritorio (usa `x` e `y`).
    Floating,
}

/// Bloque `[[bars]]` tal como aparece en `config.toml` (o `[defaults]` en un preset).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawBarConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dock: Option<DockEdge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub separator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<WindowLayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_on_top: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_on_hover: Option<bool>,
    /// Idiomas preferidos para presets multilingües (p. ej. `["es"]`, `["la", "es"]`, `["el"]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub langs: Option<Vec<String>>,
    /// Si es `true`, adapta el `accent_color` automáticamente al color litúrgico del día.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_liturgical_color: Option<bool>,
    /// Si es `false`, la barra inicia oculta (se guarda automáticamente al usar el tray).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    /// Si es `true`, la barra te sigue por todas las áreas de trabajo.
    /// Por defecto es `true` automáticamente cuando `layer = "top"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sticky: Option<bool>,
    /// Grupo de sincronización: barras con el mismo `sync_group` alinean sus ítems y
    /// se desplazan juntas al píxel (ideal para traducciones paralelas latín/español/griego).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_group: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceConfig>,
}

/// Configuración completa y validada de una barra en tiempo de ejecución.
#[derive(Debug, Clone)]
pub struct BarConfig {
    pub id: String,
    pub preset: Option<String>,
    pub dock: Option<DockEdge>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub speed: f64,
    pub opacity: f64,
    pub background: String,
    pub text_color: String,
    pub accent_color: String,
    pub font_size: u32,
    pub separator: String,
    pub layer: WindowLayer,
    pub always_on_top: Option<bool>,
    pub pause_on_hover: Option<bool>,
    pub langs: Vec<String>,
    pub auto_liturgical_color: bool,
    pub visible: bool,
    pub sticky: Option<bool>,
    pub sync_group: Option<String>,
    pub sources: Vec<SourceConfig>,
}

impl BarConfig {
    /// Altura efectiva: si no se define, se ajusta a `floor(font_size * 1.25)` (<= +25%).
    pub fn resolved_height(&self) -> u32 {
        match self.height {
            Some(h) if h > 0.0 => h.round().max(12.0) as u32,
            _ => {
                let fs = self.font_size.max(10) as f64;
                (fs * 1.25).floor().max(fs) as u32
            }
        }
    }

    pub fn resolved_layer(&self) -> WindowLayer {
        if let Some(true) = self.always_on_top {
            return WindowLayer::Top;
        }
        self.layer
    }

    pub fn resolved_dock(&self) -> DockEdge {
        match self.dock {
            Some(edge) => edge,
            None => {
                if self.y.is_some() {
                    DockEdge::Floating
                } else {
                    DockEdge::Top
                }
            }
        }
    }

    /// Por defecto, las barras en `layer = "top"` siguen todas las áreas de trabajo.
    pub fn resolved_sticky(&self) -> bool {
        self.sticky
            .unwrap_or(self.resolved_layer() == WindowLayer::Top)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SourceConfig {
    Rss {
        #[serde(default)]
        name: String,
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refresh_secs: Option<u64>,
        #[serde(default = "default_max_items")]
        max_items: usize,
    },
    TextFile {
        #[serde(default)]
        name: String,
        path: String,
        #[serde(default = "default_max_items")]
        max_items: usize,
    },
    Astronomy {
        #[serde(default)]
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refresh_secs: Option<u64>,
        /// Módulos a mostrar: "sol", "luna", "planetas", "estaciones", "tiempo"
        #[serde(default = "default_astronomy_items")]
        items: Vec<String>,
    },
    Liturgy {
        #[serde(default)]
        name: String,
        /// "hours" (Liturgia de las Horas + Salmos), "sanctoral" (Santoral del día) o "both"
        #[serde(default = "default_liturgy_mode")]
        mode: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refresh_secs: Option<u64>,
        /// Archivo opcional del santoral (por defecto `./data/santoral.toml`)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sanctoral_path: Option<String>,
        /// Sobrescribe `bar.langs` si se desea fijar idioma por fuente
        #[serde(default, skip_serializing_if = "Option::is_none")]
        langs: Option<Vec<String>>,
    },
    Calendar {
        #[serde(default)]
        name: String,
        /// Tradición calendárica: "hebrew", "islamic" o "tonalpohualli"
        tradition: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refresh_secs: Option<u64>,
        /// Sobrescribe `bar.langs` si se desea fijar idioma por fuente
        #[serde(default, skip_serializing_if = "Option::is_none")]
        langs: Option<Vec<String>>,
    },
    Observances {
        #[serde(default)]
        name: String,
        /// Ruta al archivo TOML de efemérides/días internacionales (p. ej. `./data/onu.toml`)
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refresh_secs: Option<u64>,
        /// Cantidad de próximas fechas a mostrar con cuenta regresiva
        #[serde(default = "default_upcoming_count")]
        upcoming: usize,
    },
    DailyGospel {
        #[serde(default)]
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refresh_secs: Option<u64>,
        /// Lecturas a incluir: ["FR", "PS", "GSP"] (por defecto Primera Lectura y Evangelio)
        #[serde(default = "default_gospel_readings")]
        readings: Vec<String>,
        /// Idioma de Evangelizo ("es"/"SP", "la"/"LA", "en"/"AM", etc.)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lang: Option<String>,
    },
}

pub fn default_refresh_secs() -> u64 {
    300
}
pub fn default_bar_gap() -> f64 {
    1.0
}
pub fn default_speed() -> f64 {
    65.0
}
pub fn default_opacity() -> f64 {
    0.90
}
pub fn default_background() -> String {
    "#111318".to_string()
}
pub fn default_text_color() -> String {
    "#f0f2f5".to_string()
}
pub fn default_accent_color() -> String {
    "#3b82f6".to_string()
}
pub fn default_font_size() -> u32 {
    14
}
pub fn default_separator() -> String {
    "   •   ".to_string()
}
fn default_max_items() -> usize {
    25
}
fn default_astronomy_items() -> Vec<String> {
    vec![
        "sol".to_string(),
        "luna".to_string(),
        "planetas".to_string(),
        "estaciones".to_string(),
        "tiempo".to_string(),
    ]
}
fn default_liturgy_mode() -> String {
    "hours".to_string()
}
fn default_upcoming_count() -> usize {
    3
}
fn default_gospel_readings() -> Vec<String> {
    vec!["FR".to_string(), "GSP".to_string()]
}

pub fn resolve_config_path() -> PathBuf {
    if let Ok(custom) = std::env::var("OLLIN_DESKTOP_CONFIG")
        .or_else(|_| std::env::var("NEWS_TICKERS_CONFIG"))
    {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        let local = cwd.join("config.toml");
        if local.exists() {
            return local;
        }
    }

    // Si se ejecuta directamente desde target/release o target/debug, busca config.toml en la raíz
    if let Ok(exe) = std::env::current_exe() {
        if let Some(root) = exe
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
        {
            let repo_cfg = root.join("config.toml");
            if repo_cfg.exists() {
                return repo_cfg;
            }
        }
    }

    if let Some(mut dir) = dirs::config_dir() {
        dir.push("ollin-desktop");
        dir.push("config.toml");
        return dir;
    }

    PathBuf::from("config.toml")
}

pub fn load_or_create_config(path: &Path) -> Result<AppConfig, String> {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("No se pudo crear el directorio de config: {e}"))?;
            }
        }
        fs::write(path, DEFAULT_CONFIG_TOML)
            .map_err(|e| format!("No se pudo crear config.toml inicial: {e}"))?;
    }

    load_config(path)
}

pub fn load_config(path: &Path) -> Result<AppConfig, String> {
    let raw_str = fs::read_to_string(path)
        .map_err(|e| format!("Error leyendo {}: {e}", path.display()))?;
    let mut raw: RawAppConfig = toml::from_str(&raw_str)
        .map_err(|e| format!("Error de sintaxis TOML en {}: {e}", path.display()))?;

    raw.general.bar_gap = raw.general.bar_gap.max(0.0);

    let bars = resolve_bars(path, &raw.bars);

    Ok(AppConfig {
        general: raw.general.clone(),
        location: raw.location.clone(),
        bars,
        raw,
    })
}

/// Reconstruye `AppConfig` a partir de un `RawAppConfig` modificado en memoria (p. ej. al arrastrar
/// una barra o activar un preset desde la bandeja del sistema).
pub fn rebuild_from_raw(path: &Path, mut raw: RawAppConfig) -> AppConfig {
    raw.general.bar_gap = raw.general.bar_gap.max(0.0);
    let bars = resolve_bars(path, &raw.bars);
    AppConfig {
        general: raw.general.clone(),
        location: raw.location.clone(),
        bars,
        raw,
    }
}

/// Guarda la configuración cruda en disco manteniendo los presets compactos.
pub fn save_config(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    let body = toml::to_string_pretty(&cfg.raw)
        .map_err(|e| format!("Error serializando config.toml: {e}"))?;
    let header = "\
# Configuración principal de Ollin Desktop
# Al guardar cambios en este archivo, las barras se actualizan automáticamente.
# dock: \"top\" (arriba), \"bottom\" (abajo) o \"floating\" (libre con x/y).
# layer: \"bottom\" (detrás de ventanas), \"normal\" o \"top\" (siempre encima).
# pause_on_hover: false (por defecto) o true para pausar al pasar el mouse.
# Puedes activar ciclos listos con: preset = \"astronomia\" (ver carpeta presets/).

";
    let full = format!("{header}{body}");
    fs::write(path, full).map_err(|e| format!("Error guardando {}: {e}", path.display()))
}

pub fn resolve_relative_path(config_path: &Path, raw_path: &str) -> PathBuf {
    let p = Path::new(raw_path);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    match config_path.parent() {
        Some(base) if !base.as_os_str().is_empty() => base.join(p),
        _ => p.to_path_buf(),
    }
}
