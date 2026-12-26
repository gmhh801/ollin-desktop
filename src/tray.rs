use crate::config::BarConfig;
use crate::presets::PresetInfo;
use crate::AppEvent;
use std::collections::HashMap;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use winit::event_loop::EventLoopProxy;

pub struct TrayController {
    tray: TrayIcon,
}

impl TrayController {
    pub fn new(
        bars: &[BarConfig],
        visible_bars: &HashMap<String, bool>,
        available_presets: &[PresetInfo],
        paused: bool,
        proxy: EventLoopProxy<AppEvent>,
    ) -> Result<Self, String> {
        let menu = build_menu(bars, visible_bars, available_presets, paused)?;
        let icon = create_tray_icon()?;

        let tray = TrayIconBuilder::new()
            .with_tooltip("Ollin Desktop")
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .build()
            .map_err(|e| format!("No se pudo crear ícono en bandeja del sistema: {e}"))?;

        std::thread::spawn(move || {
            let rx = MenuEvent::receiver();
            while let Ok(event) = rx.recv() {
                if proxy
                    .send_event(AppEvent::TrayAction(event.id.0))
                    .is_err()
                {
                    break;
                }
            }
        });

        Ok(Self { tray })
    }

    pub fn update_menu(
        &self,
        bars: &[BarConfig],
        visible_bars: &HashMap<String, bool>,
        available_presets: &[PresetInfo],
        paused: bool,
    ) {
        if let Ok(menu) = build_menu(bars, visible_bars, available_presets, paused) {
            self.tray.set_menu(Some(Box::new(menu)));
        }
    }
}

fn build_menu(
    bars: &[BarConfig],
    visible_bars: &HashMap<String, bool>,
    available_presets: &[PresetInfo],
    paused: bool,
) -> Result<Menu, String> {
    let menu = Menu::new();

    let pause_label = if paused {
        "Reanudar todas"
    } else {
        "Pausar todas"
    };
    let pause_item = MenuItem::with_id("toggle_pause", pause_label, true, None);
    let reload_item = MenuItem::with_id("reload_all", "Recargar config y fuentes", true, None);
    let open_cfg_item = MenuItem::with_id("open_config", "Abrir config.toml", true, None);
    let sep1 = PredefinedMenuItem::separator();

    menu.append(&pause_item).map_err(|e| e.to_string())?;
    menu.append(&reload_item).map_err(|e| e.to_string())?;
    menu.append(&open_cfg_item).map_err(|e| e.to_string())?;

    // Submenú de Presets cíclicos disponibles en `presets/*.toml`
    if !available_presets.is_empty() {
        let presets_sub = Submenu::with_id("presets_menu", "Presets cíclicos", true);
        for p in available_presets {
            let active = bars
                .iter()
                .any(|b| b.preset.as_deref() == Some(p.name.as_str()));
            let label = if p.description.is_empty() {
                p.name.clone()
            } else {
                format!("{} — {}", p.name, truncate_label(&p.description, 34))
            };
            let item = CheckMenuItem::with_id(
                format!("toggle_preset:{}", p.name),
                label,
                true,
                active,
                None,
            );
            presets_sub.append(&item).map_err(|e| e.to_string())?;
        }
        menu.append(&presets_sub).map_err(|e| e.to_string())?;
    }

    menu.append(&sep1).map_err(|e| e.to_string())?;

    for bar in bars {
        let visible = visible_bars.get(&bar.id).copied().unwrap_or(true);
        let check = CheckMenuItem::with_id(
            format!("toggle_bar:{}", bar.id),
            format!("Barra: {}", bar.id),
            true,
            visible,
            None,
        );
        menu.append(&check).map_err(|e| e.to_string())?;
    }

    let sep2 = PredefinedMenuItem::separator();
    let quit_item = MenuItem::with_id("quit", "Salir", true, None);

    menu.append(&sep2).map_err(|e| e.to_string())?;
    menu.append(&quit_item).map_err(|e| e.to_string())?;

    Ok(menu)
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else {
        let mut cut: String = chars[..max_chars.saturating_sub(1)].iter().collect();
        cut.push('…');
        cut
    }
}

fn create_tray_icon() -> Result<Icon, String> {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let idx = (y * SIZE + x) * 4;
            let in_box = (2..SIZE - 2).contains(&x) && (2..SIZE - 2).contains(&y);
            if !in_box {
                continue;
            }
            let corner = (x <= 4 || x >= SIZE - 5) && (y <= 4 || y >= SIZE - 5);
            if corner {
                continue;
            }

            let is_line1 = (9..=11).contains(&y) && (7..=24).contains(&x);
            let is_line2 = (15..=17).contains(&y) && (7..=20).contains(&x);
            let is_line3 = (21..=23).contains(&y) && (7..=24).contains(&x);
            let is_dot = (15..=17).contains(&y) && (22..=24).contains(&x);

            let color = if is_line1 || is_line2 || is_line3 {
                [248, 250, 252, 255]
            } else if is_dot {
                [96, 165, 250, 255]
            } else {
                [29, 78, 216, 255]
            };

            rgba[idx..idx + 4].copy_from_slice(&color);
        }
    }

    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32)
        .map_err(|e| format!("Error creando ícono de bandeja: {e}"))
}
