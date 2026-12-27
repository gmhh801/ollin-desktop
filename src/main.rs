// Oculta la consola extra en Windows en compilaciones release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod engine;
mod platform;
mod presets;
mod renderer;
mod sources;
mod tray;

use crate::config::{
    load_or_create_config, rebuild_from_raw, resolve_config_path, save_config, AppConfig,
    BarConfig, DockEdge, RawAppConfig, RawBarConfig, WindowLayer,
};
use crate::engine::SourceEngine;
use crate::platform::{
    apply_window_identity, configure_native_window, get_work_area, is_primary_mouse_down,
    ScreenWorkArea,
};
use crate::presets::list_available_presets;
use crate::renderer::{blit_frame, ItemHitbox, TextRenderer, TickerStrip, HANDLE_WIDTH};
use crate::sources::{sanitize_url, TickerItem};
use crate::tray::TrayController;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{CursorIcon, Window, WindowAttributes, WindowId, WindowLevel};

const FRAME_INTERVAL: Duration = Duration::from_millis(16); // ~60 FPS
const DRAG_POLL_INTERVAL: Duration = Duration::from_millis(40);
/// Distancia en píxeles para que actúe el imán contra bordes o contra otras barras.
const SNAP_THRESHOLD: i32 = 36;

#[derive(Debug)]
pub enum AppEvent {
    BarItemsUpdated {
        bar_id: String,
        items: Vec<TickerItem>,
        accent_color: Option<String>,
    },
    ConfigReloaded(AppConfig),
    TrayAction(String),
}

struct BarWindow {
    window: Arc<Window>,
    _context: softbuffer::Context<Arc<Window>>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    config: BarConfig,
    width: u32,
    height: u32,
    current_x: i32,
    current_y: i32,
    expected_pos: (i32, i32),
    ignore_move_until: Instant,
    dragging: bool,
    last_moved_at: Option<Instant>,
    items: Vec<TickerItem>,
    pending_items: Option<Vec<TickerItem>>,
    force_immediate_items: bool,
    strip: TickerStrip,
    offset_x: f64,
    hovered: bool,
    mouse_x: f64,
    hovered_hitbox: Option<ItemHitbox>,
    visible: bool,
    reconfigure_native_at: Option<Instant>,
}

impl BarWindow {
    fn redraw(&mut self, is_paused: bool) {
        if !self.visible || self.width == 0 || self.height == 0 {
            return;
        }
        let Some(nw) = NonZeroU32::new(self.width) else {
            return;
        };
        let Some(nh) = NonZeroU32::new(self.height) else {
            return;
        };
        if self.surface.resize(nw, nh).is_err() {
            return;
        }
        if let Ok(mut buffer) = self.surface.buffer_mut() {
            blit_frame(
                &mut buffer,
                self.width as usize,
                self.height as usize,
                &self.config,
                &self.strip,
                self.offset_x.floor() as usize,
                is_paused,
                self.hovered_hitbox.as_ref(),
            );
            let _ = buffer.present();
        }
    }

    fn hitbox_at_viewport_x(&self, viewport_x: usize) -> Option<ItemHitbox> {
        if self.strip.is_empty || self.strip.width == 0 {
            return None;
        }
        let strip_x = (self.offset_x.floor() as usize + viewport_x) % self.strip.width;
        self.strip
            .hitboxes
            .iter()
            .find(|hb| strip_x >= hb.x_start && strip_x < hb.x_end)
            .cloned()
    }

    fn set_programmatic_position(&mut self, x: i32, y: i32) {
        self.current_x = x;
        self.current_y = y;
        self.expected_pos = (x, y);
        self.ignore_move_until = Instant::now() + Duration::from_millis(320);
        self.window.set_outer_position(LogicalPosition::new(x, y));
    }
}

struct TickerApp {
    config_path: PathBuf,
    config: AppConfig,
    engine: SourceEngine,
    renderer: TextRenderer,
    tray: Option<TrayController>,
    proxy: EventLoopProxy<AppEvent>,
    bars: HashMap<String, BarWindow>,
    window_to_bar: HashMap<WindowId, String>,
    visible_bars: HashMap<String, bool>,
    global_paused: bool,
    initialized: bool,
    last_tick: Instant,
}

impl TickerApp {
    /// Calcula `(x, y, width, height)` exactos de cada barra respetando:
    /// - Bloques acoplados arriba (`dock = "top"`) sin huecos al ocultar barras
    /// - Bloques acoplados abajo (`dock = "bottom"`) sin huecos al ocultar barras
    /// - Barras libres (`dock = "floating"`) en sus coordenadas `(x, y)`
    fn compute_layout(&self, work: ScreenWorkArea) -> HashMap<String, (i32, i32, u32, u32)> {
        let mut out = HashMap::new();
        let bar_gap = self.config.general.bar_gap.round().max(0.0) as i32;

        // 1. Bloque superior (de arriba hacia abajo)
        let mut top_y = work.y;
        for bar in &self.config.bars {
            if bar.resolved_dock() != DockEdge::Top {
                continue;
            }
            let h = bar.resolved_height();
            let w = bar
                .width
                .map(|v| v.round().max(200.0) as u32)
                .unwrap_or(work.width);
            let x = bar.x.map(|v| v.round() as i32).unwrap_or(work.x);
            let visible = self.visible_bars.get(&bar.id).copied().unwrap_or(true);
            out.insert(bar.id.clone(), (x, top_y, w, h));
            if visible {
                top_y += h as i32 + bar_gap;
            }
        }

        // 2. Bloque inferior (apilado pegado al borde inferior, conservando orden arriba->abajo)
        let visible_bottom_heights: Vec<u32> = self
            .config
            .bars
            .iter()
            .filter(|b| {
                b.resolved_dock() == DockEdge::Bottom
                    && self.visible_bars.get(&b.id).copied().unwrap_or(true)
            })
            .map(|b| b.resolved_height())
            .collect();

        let total_bottom_h: i32 = if visible_bottom_heights.is_empty() {
            0
        } else {
            visible_bottom_heights.iter().map(|&h| h as i32).sum::<i32>()
                + bar_gap * (visible_bottom_heights.len() as i32 - 1)
        };
        let work_bottom = work.y + work.height as i32;
        let mut bot_y = work_bottom - total_bottom_h;

        for bar in &self.config.bars {
            if bar.resolved_dock() != DockEdge::Bottom {
                continue;
            }
            let h = bar.resolved_height();
            let w = bar
                .width
                .map(|v| v.round().max(200.0) as u32)
                .unwrap_or(work.width);
            let x = bar.x.map(|v| v.round() as i32).unwrap_or(work.x);
            let visible = self.visible_bars.get(&bar.id).copied().unwrap_or(true);
            out.insert(bar.id.clone(), (x, bot_y, w, h));
            if visible {
                bot_y += h as i32 + bar_gap;
            }
        }

        // 3. Barras flotantes libres
        for bar in &self.config.bars {
            if bar.resolved_dock() != DockEdge::Floating {
                continue;
            }
            let h = bar.resolved_height();
            let w = bar
                .width
                .map(|v| v.round().max(200.0) as u32)
                .unwrap_or(work.width);
            let x = bar.x.map(|v| v.round() as i32).unwrap_or(work.x);
            let y = bar.y.map(|v| v.round() as i32).unwrap_or(work.y);
            out.insert(bar.id.clone(), (x, y, w, h));
        }

        out
    }

    /// Reubica las ventanas existentes según el layout calculado (sin recrearlas ni perder ítems).
    fn apply_layout(&mut self, event_loop: &ActiveEventLoop) {
        let work = get_work_area(event_loop);
        let layout = self.compute_layout(work);

        for bar_cfg in &self.config.bars {
            if let (Some(bar), Some(&(x, y, _w, _h))) =
                (self.bars.get_mut(&bar_cfg.id), layout.get(&bar_cfg.id))
            {
                bar.config = bar_cfg.clone();
                bar.dragging = false;
                bar.last_moved_at = None;
                bar.set_programmatic_position(x, y);
            }
        }
    }

    fn sync_windows(&mut self, event_loop: &ActiveEventLoop) {
        let desired_ids: HashSet<String> = self.config.bars.iter().map(|b| b.id.clone()).collect();

        let to_remove: Vec<String> = self
            .bars
            .keys()
            .filter(|id| !desired_ids.contains(*id))
            .cloned()
            .collect();
        for id in to_remove {
            if let Some(bar) = self.bars.remove(&id) {
                self.window_to_bar.remove(&bar.window.id());
            }
            self.visible_bars.remove(&id);
        }

        for bar_cfg in &self.config.bars {
            self.visible_bars
                .entry(bar_cfg.id.clone())
                .or_insert(bar_cfg.visible);
        }

        let work = get_work_area(event_loop);
        let layout = self.compute_layout(work);

        for bar_cfg in &self.config.bars {
            let &(x, y, width, height) = layout.get(&bar_cfg.id).unwrap();
            let layer = bar_cfg.resolved_layer();
            let is_visible = self.visible_bars.get(&bar_cfg.id).copied().unwrap_or(true);

            if let Some(existing) = self.bars.get_mut(&bar_cfg.id) {
                existing.config = bar_cfg.clone();
                existing.width = width;
                existing.height = height;
                existing.visible = is_visible;

                let logical_size = LogicalSize::new(width, height);
                existing.window.set_min_inner_size(Some(logical_size));
                existing.window.set_max_inner_size(Some(logical_size));
                let _ = existing.window.request_inner_size(logical_size);
                existing.set_programmatic_position(x, y);
                existing.window.set_window_level(to_winit_level(layer));
                existing.window.set_visible(is_visible);
                configure_native_window(
                    &existing.window,
                    layer,
                    bar_cfg.opacity,
                    bar_cfg.resolved_sticky(),
                    true,
                );

                let viewport_w = width.saturating_sub(HANDLE_WIDTH);
                existing.strip = self.renderer.build_strip(
                    &existing.config,
                    &existing.items,
                    viewport_w,
                    height,
                );
                existing.offset_x = 0.0;
                existing.hovered_hitbox = None;
                existing.force_immediate_items = true;
                existing.reconfigure_native_at =
                    Some(Instant::now() + Duration::from_millis(350));
                let paused = is_bar_paused(
                    self.global_paused,
                    self.config.general.pause_on_hover,
                    existing,
                );
                existing.redraw(paused);
            } else {
                let logical_size = LogicalSize::new(width, height);
                let attrs = apply_window_identity(
                    WindowAttributes::default()
                        .with_title(format!("Ollin Desktop - {}", bar_cfg.id))
                        .with_decorations(false)
                        .with_inner_size(logical_size)
                        .with_min_inner_size(logical_size)
                        .with_max_inner_size(logical_size)
                        .with_position(LogicalPosition::new(x, y))
                        .with_resizable(false)
                        .with_window_level(to_winit_level(layer))
                        .with_visible(is_visible),
                    &format!("ollin-desktop-{}", bar_cfg.id),
                );

                match event_loop.create_window(attrs) {
                    Ok(raw_win) => {
                        let window = Arc::new(raw_win);
                        window.set_outer_position(LogicalPosition::new(x, y));
                        configure_native_window(
                            &window,
                            layer,
                            bar_cfg.opacity,
                            bar_cfg.resolved_sticky(),
                            false,
                        );

                        let context = match softbuffer::Context::new(window.clone()) {
                            Ok(c) => c,
                            Err(e) => {
                                eprintln!(
                                    "[Ollin] Error creando contexto softbuffer para '{}': {e}",
                                    bar_cfg.id
                                );
                                continue;
                            }
                        };
                        let surface = match softbuffer::Surface::new(&context, window.clone()) {
                            Ok(s) => s,
                            Err(e) => {
                                eprintln!(
                                    "[Ollin] Error creando superficie para '{}': {e}",
                                    bar_cfg.id
                                );
                                continue;
                            }
                        };

                        let viewport_w = width.saturating_sub(HANDLE_WIDTH);
                        let strip = self
                            .renderer
                            .build_strip(bar_cfg, &[], viewport_w, height);

                        let wid = window.id();
                        let mut bar_win = BarWindow {
                            window,
                            _context: context,
                            surface,
                            config: bar_cfg.clone(),
                            width,
                            height,
                            current_x: x,
                            current_y: y,
                            expected_pos: (x, y),
                            ignore_move_until: Instant::now() + Duration::from_millis(350),
                            dragging: false,
                            last_moved_at: None,
                            items: Vec::new(),
                            pending_items: None,
                            force_immediate_items: true,
                            strip,
                            offset_x: 0.0,
                            hovered: false,
                            mouse_x: 0.0,
                            hovered_hitbox: None,
                            visible: is_visible,
                            reconfigure_native_at: Some(
                                Instant::now() + Duration::from_millis(350),
                            ),
                        };
                        let paused = is_bar_paused(
                            self.global_paused,
                            self.config.general.pause_on_hover,
                            &bar_win,
                        );
                        bar_win.redraw(paused);

                        self.window_to_bar.insert(wid, bar_cfg.id.clone());
                        self.bars.insert(bar_cfg.id.clone(), bar_win);
                    }
                    Err(e) => {
                        eprintln!(
                            "[Ollin] Error creando ventana para '{}': {e}",
                            bar_cfg.id
                        );
                    }
                }
            }
        }
    }

    /// Aplica el imán por proximidad (bordes superior/inferior u otras barras flotantes),
    /// reordena el bloque si aplica y guarda automáticamente en `config.toml`.
    fn finalize_bar_drop(&mut self, event_loop: &ActiveEventLoop, moved_id: &str) {
        let Some((drop_x, drop_y, drop_h, is_full_width)) = self.bars.get(moved_id).map(|b| {
            (
                b.current_x,
                b.current_y,
                b.height as i32,
                b.config.width.is_none(),
            )
        }) else {
            return;
        };

        let work = get_work_area(event_loop);
        let work_top = work.y;
        let work_bottom = work.y + work.height as i32;
        let bar_gap = self.config.general.bar_gap.round().max(0.0) as i32;
        let drop_center_y = drop_y + drop_h / 2;

        // Límites actuales de los bloques superior e inferior (excluyendo la barra arrastrada)
        let mut top_stack_bottom = work_top;
        let mut bottom_stack_top = work_bottom;

        for (id, bw) in &self.bars {
            if id == moved_id || !bw.visible {
                continue;
            }
            match bw.config.resolved_dock() {
                DockEdge::Top => {
                    top_stack_bottom = top_stack_bottom.max(bw.current_y + bw.height as i32);
                }
                DockEdge::Bottom => {
                    bottom_stack_top = bottom_stack_top.min(bw.current_y);
                }
                DockEdge::Floating => {}
            }
        }

        let near_top = drop_y <= top_stack_bottom + SNAP_THRESHOLD;
        let near_bottom = (drop_y + drop_h) >= bottom_stack_top - SNAP_THRESHOLD;

        if near_top {
            if let Some(cfg) = self.config.bars.iter_mut().find(|b| b.id == moved_id) {
                cfg.dock = Some(DockEdge::Top);
                cfg.x = None;
                cfg.y = None;
            }
            self.reorder_docked_bars(DockEdge::Top);
        } else if near_bottom {
            if let Some(cfg) = self.config.bars.iter_mut().find(|b| b.id == moved_id) {
                cfg.dock = Some(DockEdge::Bottom);
                cfg.x = None;
                cfg.y = None;
            }
            self.reorder_docked_bars(DockEdge::Bottom);
        } else {
            // Imán contra otras barras flotantes visibles
            let mut final_y = drop_y.clamp(work_top, (work_bottom - drop_h).max(work_top));
            let mut final_x = if is_full_width || (drop_x - work.x).abs() <= SNAP_THRESHOLD {
                work.x
            } else {
                drop_x
            };

            let mut best_dist = SNAP_THRESHOLD + 1;
            for (id, other) in &self.bars {
                if id == moved_id || !other.visible || other.config.resolved_dock() != DockEdge::Floating
                {
                    continue;
                }
                let oy = other.current_y;
                let oh = other.height as i32;
                let snap_above_y = oy - drop_h - bar_gap;
                let snap_below_y = oy + oh + bar_gap;

                let overlaps = drop_y < oy + oh && (drop_y + drop_h) > oy;
                let candidate_y = if overlaps {
                    if drop_center_y < oy + oh / 2 {
                        snap_above_y
                    } else {
                        snap_below_y
                    }
                } else {
                    let da = (drop_y - snap_above_y).abs();
                    let db = (drop_y - snap_below_y).abs();
                    if da <= db {
                        snap_above_y
                    } else {
                        snap_below_y
                    }
                };

                let dist = if overlaps {
                    0
                } else {
                    (drop_y - candidate_y).abs()
                };

                if dist < best_dist {
                    best_dist = dist;
                    final_y = candidate_y.clamp(work_top, (work_bottom - drop_h).max(work_top));
                    if is_full_width {
                        final_x = work.x;
                    } else if (drop_x - other.current_x).abs() <= SNAP_THRESHOLD {
                        final_x = other.current_x;
                    }
                }
            }

            if let Some(cfg) = self.config.bars.iter_mut().find(|b| b.id == moved_id) {
                cfg.dock = Some(DockEdge::Floating);
                cfg.x = if is_full_width && final_x == work.x {
                    None
                } else {
                    Some(final_x as f64)
                };
                cfg.y = Some(final_y as f64);
            }
        }

        // Sincronizar cambios de dock/x/y/orden hacia `config.raw.bars` preservando presets compactos
        self.sync_layout_into_raw();

        // Aplicar posiciones exactas y guardar sin recargar fuentes
        self.apply_layout(event_loop);
        self.update_tray();
        self.engine
            .suppress_config_reload_for(Duration::from_millis(900));
        if let Err(err) = save_config(&self.config_path, &self.config) {
            eprintln!("[Ollin] No se pudo guardar la nueva ubicación: {err}");
        }
    }

    /// Actualiza `config.raw.bars` con el nuevo orden y las coordenadas/dock actuales
    /// sin expandir los campos heredados de los presets.
    fn sync_layout_into_raw(&mut self) {
        let mut raw_by_id: HashMap<String, RawBarConfig> = HashMap::new();
        for raw in &self.config.raw.bars {
            let key = raw
                .id
                .clone()
                .or_else(|| {
                    raw.preset.as_deref().and_then(|p| {
                        presets::load_preset(&self.config_path, p)
                            .ok()
                            .and_then(|pf| pf.defaults.id)
                    })
                })
                .or_else(|| raw.preset.clone())
                .unwrap_or_default();
            if !key.is_empty() {
                raw_by_id.insert(key, raw.clone());
            }
        }

        let mut next_raw_bars = Vec::with_capacity(self.config.bars.len());
        for bar in &self.config.bars {
            let mut raw = raw_by_id.remove(&bar.id).unwrap_or_else(|| RawBarConfig {
                id: Some(bar.id.clone()),
                preset: bar.preset.clone(),
                sources: bar.sources.clone(),
                ..Default::default()
            });
            raw.dock = bar.dock;
            raw.x = bar.x;
            raw.y = bar.y;
            let is_vis = self.visible_bars.get(&bar.id).copied().unwrap_or(bar.visible);
            raw.visible = if is_vis { None } else { Some(false) };
            next_raw_bars.push(raw);
        }
        self.config.raw.bars = next_raw_bars;
    }

    /// Activa o desactiva un preset desde la bandeja del sistema y lo persiste en `config.toml`.
    fn toggle_preset(&mut self, event_loop: &ActiveEventLoop, preset_name: &str) {
        let mut next_raw = self.config.raw.clone();
        let before = next_raw.bars.len();
        next_raw
            .bars
            .retain(|b| b.preset.as_deref() != Some(preset_name));

        if next_raw.bars.len() == before {
            // No estaba activo -> agregarlo como bloque mínimo `preset = "..."`
            next_raw.bars.push(RawBarConfig {
                preset: Some(preset_name.to_string()),
                ..Default::default()
            });
        }

        self.config = rebuild_from_raw(&self.config_path, next_raw);
        self.sync_windows(event_loop);
        self.engine.start_for_config(&self.config);
        self.update_tray();
        self.engine
            .suppress_config_reload_for(Duration::from_millis(900));
        if let Err(err) = save_config(&self.config_path, &self.config) {
            eprintln!("[Ollin] No se pudo guardar cambio de preset: {err}");
        }
    }

    /// Ordena las barras pertenecientes a `target_edge` según su posición vertical actual.
    fn reorder_docked_bars(&mut self, target_edge: DockEdge) {
        let indices: Vec<usize> = self
            .config
            .bars
            .iter()
            .enumerate()
            .filter(|(_, b)| b.resolved_dock() == target_edge)
            .map(|(i, _)| i)
            .collect();

        let mut group: Vec<(i32, usize, BarConfig)> = indices
            .iter()
            .map(|&idx| {
                let b = &self.config.bars[idx];
                let cy = self
                    .bars
                    .get(&b.id)
                    .map(|bw| bw.current_y + (bw.height as i32) / 2)
                    .unwrap_or(i32::MAX / 2);
                (cy, idx, b.clone())
            })
            .collect();

        group.sort_by_key(|(cy, idx, _)| (*cy, *idx));

        for (&slot_idx, (_, _, bar_cfg)) in indices.iter().zip(group.into_iter()) {
            self.config.bars[slot_idx] = bar_cfg;
        }
    }

    fn clear_all_hover(&mut self) {
        for bar in self.bars.values_mut() {
            bar.hovered = false;
            bar.hovered_hitbox = None;
            bar.window.set_cursor(CursorIcon::Default);
        }
    }

    fn update_tray(&self) {
        if let Some(ref tray) = self.tray {
            let available_presets = list_available_presets(&self.config_path);
            tray.update_menu(
                &self.config.bars,
                &self.visible_bars,
                &available_presets,
                self.global_paused,
            );
        }
    }

    fn has_animating_bar(&self) -> bool {
        if self.global_paused {
            return false;
        }
        let default_poh = self.config.general.pause_on_hover;
        let paused_groups = self.paused_sync_groups();
        self.bars.values().any(|b| {
            let group_paused = b
                .config
                .sync_group
                .as_deref()
                .map(|g| paused_groups.contains(g))
                .unwrap_or(false);
            b.visible
                && !b.strip.is_empty
                && !group_paused
                && !is_bar_paused(false, default_poh, b)
        })
    }

    fn paused_sync_groups(&self) -> HashSet<String> {
        let mut paused = HashSet::new();
        let default_poh = self.config.general.pause_on_hover;
        for bar in self.bars.values() {
            if let Some(ref g) = bar.config.sync_group {
                if bar.visible && is_bar_paused(self.global_paused, default_poh, bar) {
                    paused.insert(g.clone());
                }
            }
        }
        paused
    }

    /// Reconstruye todas las barras de un `sync_group` con anchos de columna idénticos
    /// y el mismo `offset_x`, garantizando alineación traducción-a-traducción sin deriva.
    fn rebuild_sync_group(&mut self, group_name: &str, reset_offset: bool) {
        let member_ids: Vec<String> = self
            .config
            .bars
            .iter()
            .filter(|b| b.sync_group.as_deref() == Some(group_name))
            .map(|b| b.id.clone())
            .filter(|id| {
                self.bars
                    .get(id)
                    .map(|bw| !bw.items.is_empty())
                    .unwrap_or(false)
            })
            .collect();

        if member_ids.len() < 2 {
            return;
        }

        let mut max_slots: Vec<usize> = Vec::new();
        let mut max_vp_w: u32 = 100;

        for id in &member_ids {
            if let Some(bar) = self.bars.get(id) {
                let vp_w = bar.width.saturating_sub(HANDLE_WIDTH);
                max_vp_w = max_vp_w.max(vp_w);
                let widths =
                    self.renderer
                        .measure_item_widths(&bar.config, &bar.items, bar.height);
                if widths.len() > max_slots.len() {
                    max_slots.resize(widths.len(), 0);
                }
                for (i, w) in widths.into_iter().enumerate() {
                    max_slots[i] = max_slots[i].max(w);
                }
            }
        }

        let shared_offset = if reset_offset {
            0.0
        } else {
            self.bars
                .get(&member_ids[0])
                .map(|b| b.offset_x)
                .unwrap_or(0.0)
        };

        let global_paused = self.global_paused;
        let default_poh = self.config.general.pause_on_hover;

        for id in &member_ids {
            if let Some(bar) = self.bars.get_mut(id) {
                bar.strip = self.renderer.build_strip_aligned(
                    &bar.config,
                    &bar.items,
                    max_vp_w,
                    bar.height,
                    Some(&max_slots),
                );
                bar.offset_x = if bar.strip.width > 0 {
                    shared_offset % (bar.strip.width as f64)
                } else {
                    0.0
                };
                bar.hovered_hitbox = None;
                let paused = is_bar_paused(global_paused, default_poh, bar);
                bar.redraw(paused);
                bar.window.request_redraw();
            }
        }
    }

    fn has_pending_native_config(&self) -> bool {
        self.bars
            .values()
            .any(|b| b.visible && b.reconfigure_native_at.is_some())
    }

    fn has_dragging_bar(&self) -> bool {
        self.bars.values().any(|b| b.dragging)
    }
}

impl ApplicationHandler<AppEvent> for TickerApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.initialized {
            return;
        }
        self.initialized = true;

        for bar in &self.config.bars {
            self.visible_bars
                .entry(bar.id.clone())
                .or_insert(bar.visible);
        }

        let available_presets = list_available_presets(&self.config_path);
        match TrayController::new(
            &self.config.bars,
            &self.visible_bars,
            &available_presets,
            self.global_paused,
            self.proxy.clone(),
        ) {
            Ok(tray) => self.tray = Some(tray),
            Err(err) => eprintln!("[Ollin] Aviso bandeja del sistema: {err}"),
        }

        self.sync_windows(event_loop);
        self.engine.start_for_config(&self.config);
        self.engine.spawn_config_watcher();
        self.last_tick = Instant::now();
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.last_tick + FRAME_INTERVAL));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::BarItemsUpdated {
                bar_id,
                items,
                accent_color,
            } => {
                let default_poh = self.config.general.pause_on_hover;
                let global_paused = self.global_paused;
                let mut sync_group_to_rebuild: Option<(String, bool)> = None;

                if let Some(bar) = self.bars.get_mut(&bar_id) {
                    let mut color_changed = false;
                    if bar.config.auto_liturgical_color {
                        if let Some(hex) = accent_color {
                            if bar.config.accent_color != hex {
                                bar.config.accent_color = hex;
                                color_changed = true;
                            }
                        }
                    }

                    let had_items = !bar.items.is_empty();
                    let forced = bar.force_immediate_items;
                    if !had_items || items.is_empty() || color_changed || forced {
                        bar.items = items;
                        bar.pending_items = None;
                        bar.force_immediate_items = false;
                        let viewport_w = bar.width.saturating_sub(HANDLE_WIDTH);
                        bar.strip = self.renderer.build_strip(
                            &bar.config,
                            &bar.items,
                            viewport_w,
                            bar.height,
                        );
                        if !had_items || bar.items.is_empty() || forced {
                            bar.offset_x = 0.0;
                        }
                        bar.hovered_hitbox = None;
                        let paused = is_bar_paused(global_paused, default_poh, bar);
                        bar.redraw(paused);
                        bar.window.request_redraw();
                        if let Some(ref g) = bar.config.sync_group {
                            sync_group_to_rebuild = Some((g.clone(), !had_items || forced));
                        }
                    } else {
                        bar.pending_items = Some(items);
                    }
                }

                if let Some((group_name, reset_offset)) = sync_group_to_rebuild {
                    self.rebuild_sync_group(&group_name, reset_offset);
                }

                if self.has_animating_bar() {
                    let now = Instant::now();
                    self.last_tick = now;
                    event_loop.set_control_flow(ControlFlow::WaitUntil(now + FRAME_INTERVAL));
                }
            }
            AppEvent::ConfigReloaded(new_cfg) => {
                // Respetar cambios explícitos de `visible` hechos al editar config.toml
                for bar in &new_cfg.bars {
                    self.visible_bars.insert(bar.id.clone(), bar.visible);
                }
                self.config = new_cfg;
                self.sync_windows(event_loop);
                self.engine.start_for_config(&self.config);
                self.update_tray();
            }
            AppEvent::TrayAction(action) => {
                // Al abrir el menú del tray sobre las barras, X11 captura el puntero sin enviar
                // `CursorLeft`; limpiamos el estado hover para que las barras sigan corriendo.
                self.clear_all_hover();
                self.last_tick = Instant::now();

                match action.as_str() {
                    "toggle_pause" => {
                        self.global_paused = !self.global_paused;
                        let default_poh = self.config.general.pause_on_hover;
                        let global_paused = self.global_paused;
                        for bar in self.bars.values_mut() {
                            let paused = is_bar_paused(global_paused, default_poh, bar);
                            bar.redraw(paused);
                        }
                        self.update_tray();
                    }
                    "reload_all" => {
                        self.engine.trigger_manual_reload();
                    }
                    "open_config" => {
                        if let Err(e) = open::that_detached(&self.config_path) {
                            eprintln!("[Ollin] No se pudo abrir config.toml: {e}");
                        }
                    }
                    "quit" => {
                        event_loop.exit();
                    }
                    other => {
                        if let Some(preset_name) = other.strip_prefix("toggle_preset:") {
                            let name = preset_name.to_string();
                            self.toggle_preset(event_loop, &name);
                        } else if let Some(bar_id) = other.strip_prefix("toggle_bar:") {
                            let now_visible = {
                                let entry = self
                                    .visible_bars
                                    .entry(bar_id.to_string())
                                    .or_insert(true);
                                *entry = !*entry;
                                *entry
                            };
                            if let Some(bar) = self.bars.get_mut(bar_id) {
                                bar.visible = now_visible;
                                bar.config.visible = now_visible;
                                bar.window.set_visible(now_visible);
                                if now_visible {
                                    bar.reconfigure_native_at =
                                        Some(Instant::now() + Duration::from_millis(250));
                                    configure_native_window(
                                        &bar.window,
                                        bar.config.resolved_layer(),
                                        bar.config.opacity,
                                        bar.config.resolved_sticky(),
                                        true,
                                    );
                                }
                            }
                            if let Some(cfg) = self.config.bars.iter_mut().find(|b| b.id == bar_id)
                            {
                                cfg.visible = now_visible;
                            }
                            // Recorrer barras acopladas para no dejar huecos al ocultar/mostrar
                            self.apply_layout(event_loop);
                            let default_poh = self.config.general.pause_on_hover;
                            let global_paused = self.global_paused;
                            for bar in self.bars.values_mut() {
                                let paused = is_bar_paused(global_paused, default_poh, bar);
                                bar.redraw(paused);
                            }
                            self.update_tray();
                            // Persistir visibilidad en config.toml para que se recuerde al reiniciar
                            self.sync_layout_into_raw();
                            self.engine
                                .suppress_config_reload_for(Duration::from_millis(900));
                            if let Err(err) = save_config(&self.config_path, &self.config) {
                                eprintln!(
                                    "[Ollin] No se pudo guardar visibilidad de barra: {err}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(bar_id) = self.window_to_bar.get(&window_id).cloned() else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => {
                if let Some(bar) = self.bars.get_mut(&bar_id) {
                    bar.visible = false;
                    bar.config.visible = false;
                    bar.hovered = false;
                    bar.hovered_hitbox = None;
                    bar.window.set_visible(false);
                }
                if let Some(cfg) = self.config.bars.iter_mut().find(|b| b.id == bar_id) {
                    cfg.visible = false;
                }
                self.visible_bars.insert(bar_id, false);
                self.apply_layout(event_loop);
                self.update_tray();
                self.sync_layout_into_raw();
                self.engine
                    .suppress_config_reload_for(Duration::from_millis(900));
                let _ = save_config(&self.config_path, &self.config);
            }
            WindowEvent::Moved(pos) => {
                if let Some(bar) = self.bars.get_mut(&bar_id) {
                    let scale = bar.window.scale_factor().max(0.5);
                    let lx = (pos.x as f64 / scale).round() as i32;
                    let ly = (pos.y as f64 / scale).round() as i32;
                    bar.current_x = lx;
                    bar.current_y = ly;

                    let is_programmatic = Instant::now() < bar.ignore_move_until
                        || (lx - bar.expected_pos.0).abs() <= 1
                            && (ly - bar.expected_pos.1).abs() <= 1;

                    if !is_programmatic {
                        bar.dragging = true;
                        bar.last_moved_at = Some(Instant::now());
                    }
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(bar) = self.bars.get_mut(&bar_id) {
                    if size.width > 0 && size.height > 0 {
                        let scale = bar.window.scale_factor().max(0.5);
                        let lw = (size.width as f64 / scale).round() as u32;
                        let lh = (size.height as f64 / scale).round() as u32;
                        let size_changed = lw != bar.width || lh != bar.height;
                        bar.width = size.width;
                        bar.height = size.height;
                        if size_changed {
                            let viewport_w = bar.width.saturating_sub(HANDLE_WIDTH);
                            bar.strip = self.renderer.build_strip(
                                &bar.config,
                                &bar.items,
                                viewport_w,
                                bar.height,
                            );
                        }
                        let paused = is_bar_paused(
                            self.global_paused,
                            self.config.general.pause_on_hover,
                            bar,
                        );
                        bar.redraw(paused);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(bar) = self.bars.get_mut(&bar_id) {
                    let paused = is_bar_paused(
                        self.global_paused,
                        self.config.general.pause_on_hover,
                        bar,
                    );
                    bar.redraw(paused);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let default_poh = self.config.general.pause_on_hover;
                let global_paused = self.global_paused;
                if let Some(bar) = self.bars.get_mut(&bar_id) {
                    bar.mouse_x = position.x;
                    let handle_limit = HANDLE_WIDTH as f64;

                    if position.x < handle_limit {
                        let changed = bar.hovered || bar.hovered_hitbox.is_some();
                        bar.hovered = false;
                        bar.hovered_hitbox = None;
                        bar.window.set_cursor(CursorIcon::Grab);
                        if changed {
                            let paused = is_bar_paused(global_paused, default_poh, bar);
                            bar.redraw(paused);
                        }
                    } else {
                        let vp_x = (position.x - handle_limit).max(0.0) as usize;
                        let next_hb = bar.hitbox_at_viewport_x(vp_x);
                        let hb_changed = match (&bar.hovered_hitbox, &next_hb) {
                            (Some(a), Some(b)) => a.x_start != b.x_start || a.url != b.url,
                            (None, None) => false,
                            _ => true,
                        };
                        let was_hovered = bar.hovered;
                        bar.hovered = true;
                        bar.hovered_hitbox = next_hb;
                        bar.window.set_cursor(if bar.hovered_hitbox.is_some() {
                            CursorIcon::Pointer
                        } else {
                            CursorIcon::Default
                        });
                        if (!was_hovered && bar.config.pause_on_hover.unwrap_or(default_poh))
                            || hb_changed
                        {
                            let paused = is_bar_paused(global_paused, default_poh, bar);
                            bar.redraw(paused);
                        }
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                let default_poh = self.config.general.pause_on_hover;
                let global_paused = self.global_paused;
                if let Some(bar) = self.bars.get_mut(&bar_id) {
                    if bar.hovered || bar.hovered_hitbox.is_some() {
                        bar.hovered = false;
                        bar.hovered_hitbox = None;
                        bar.window.set_cursor(CursorIcon::Default);
                        let paused = is_bar_paused(global_paused, default_poh, bar);
                        bar.redraw(paused);
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(bar) = self.bars.get(&bar_id) {
                    if bar.mouse_x < HANDLE_WIDTH as f64 {
                        let _ = bar.window.drag_window();
                    } else if let Some(ref hb) = bar.hovered_hitbox {
                        if let Some(safe_url) = sanitize_url(&hb.url) {
                            if let Err(e) = open::that_detached(&safe_url) {
                                eprintln!("[Ollin] No se pudo abrir {safe_url}: {e}");
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // 1. Detectar cuándo el usuario soltó una barra arrastrada para aplicar el imán
        let now = Instant::now();
        let finished_drags: Vec<String> = self
            .bars
            .iter()
            .filter_map(|(id, bar)| {
                if !bar.dragging {
                    return None;
                }
                let last_moved = bar.last_moved_at?;
                let since_move = now.saturating_duration_since(last_moved);
                if since_move < Duration::from_millis(60) {
                    return None;
                }
                let dropped = match is_primary_mouse_down() {
                    Some(false) => true,
                    Some(true) => false,
                    None => since_move >= Duration::from_millis(220),
                };
                if dropped {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect();

        for id in finished_drags {
            self.finalize_bar_drop(event_loop, &id);
        }

        // 1b. Reaplicar propiedades X11 y posición tras mapear ventanas
        // (elimina entradas de barra de tareas y corrige colocación inicial en KWin/XWayland)
        for bar in self.bars.values_mut() {
            if let Some(at) = bar.reconfigure_native_at {
                if now >= at {
                    bar.reconfigure_native_at = None;
                    if bar.visible {
                        let (ex, ey) = bar.expected_pos;
                        bar.set_programmatic_position(ex, ey);
                        configure_native_window(
                            &bar.window,
                            bar.config.resolved_layer(),
                            bar.config.opacity,
                            bar.config.resolved_sticky(),
                            true,
                        );
                    }
                }
            }
        }

        // 2. Animar desplazamiento de las barras activas
        let animating = self.has_animating_bar();
        let dragging = self.has_dragging_bar();
        let pending_native = self.has_pending_native_config();

        if !animating {
            self.last_tick = now;
            if dragging || pending_native {
                event_loop.set_control_flow(ControlFlow::WaitUntil(now + DRAG_POLL_INTERVAL));
            } else {
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            return;
        }

        let elapsed = now.saturating_duration_since(self.last_tick);
        if elapsed >= FRAME_INTERVAL {
            let dt = elapsed.as_secs_f64().min(0.1);
            self.last_tick = now;

            let global_paused = self.global_paused;
            let default_poh = self.config.general.pause_on_hover;
            let paused_groups = self.paused_sync_groups();

            // Velocidad compartida por cada `sync_group` (la de la primera barra del grupo)
            let mut group_speed: HashMap<String, f64> = HashMap::new();
            let mut group_next_offset: HashMap<String, f64> = HashMap::new();
            for cfg in &self.config.bars {
                if let Some(ref g) = cfg.sync_group {
                    group_speed.entry(g.clone()).or_insert(cfg.speed);
                }
            }

            let mut groups_to_resync: HashSet<String> = HashSet::new();

            for bar in self.bars.values_mut() {
                if !bar.visible || bar.strip.is_empty || bar.strip.width == 0 {
                    continue;
                }
                if let Some(ref g) = bar.config.sync_group {
                    if paused_groups.contains(g) {
                        continue;
                    }
                } else if is_bar_paused(global_paused, default_poh, bar) {
                    continue;
                }

                let speed = bar
                    .config
                    .sync_group
                    .as_deref()
                    .and_then(|g| group_speed.get(g).copied())
                    .unwrap_or(bar.config.speed);

                let next_offset = if let Some(ref g) = bar.config.sync_group {
                    *group_next_offset
                        .entry(g.clone())
                        .or_insert_with(|| bar.offset_x + speed * dt)
                } else {
                    bar.offset_x + speed * dt
                };

                bar.offset_x = next_offset;
                if bar.offset_x >= bar.strip.width as f64 {
                    if let Some(next_items) = bar.pending_items.take() {
                        bar.items = next_items;
                        let viewport_w = bar.width.saturating_sub(HANDLE_WIDTH);
                        bar.strip = self.renderer.build_strip(
                            &bar.config,
                            &bar.items,
                            viewport_w,
                            bar.height,
                        );
                        bar.offset_x = 0.0;
                        if let Some(ref g) = bar.config.sync_group {
                            groups_to_resync.insert(g.clone());
                        }
                    } else {
                        bar.offset_x -= bar.strip.width as f64;
                    }
                }
                if bar.hovered && bar.mouse_x >= HANDLE_WIDTH as f64 {
                    let vp_x = (bar.mouse_x - HANDLE_WIDTH as f64).max(0.0) as usize;
                    bar.hovered_hitbox = bar.hitbox_at_viewport_x(vp_x);
                    bar.window.set_cursor(if bar.hovered_hitbox.is_some() {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    });
                }
                bar.window.request_redraw();
            }

            for g in groups_to_resync {
                self.rebuild_sync_group(&g, true);
            }
        }

        event_loop.set_control_flow(ControlFlow::WaitUntil(self.last_tick + FRAME_INTERVAL));
    }
}

fn is_bar_paused(global_paused: bool, default_pause_on_hover: bool, bar: &BarWindow) -> bool {
    let pause_on_hover = bar.config.pause_on_hover.unwrap_or(default_pause_on_hover);
    global_paused || (pause_on_hover && bar.hovered)
}

fn to_winit_level(layer: WindowLayer) -> WindowLevel {
    match layer {
        WindowLayer::Bottom => WindowLevel::AlwaysOnBottom,
        WindowLayer::Normal => WindowLevel::Normal,
        WindowLayer::Top => WindowLevel::AlwaysOnTop,
    }
}

fn main() {
    let config_path = resolve_config_path();
    let initial_config = load_or_create_config(&config_path).unwrap_or_else(|err| {
        eprintln!("[Ollin] Error cargando config ({err}), usando configuración vacía");
        let empty_raw = RawAppConfig {
            general: config::GeneralConfig::default(),
            location: None,
            bars: Vec::new(),
        };
        AppConfig {
            general: config::GeneralConfig::default(),
            location: None,
            bars: Vec::new(),
            raw: empty_raw,
        }
    });

    println!(
        "[Ollin] Modo nativo (Rust + winit + softbuffer) | config: {}",
        config_path.display()
    );

    let mut builder = EventLoop::<AppEvent>::with_user_event();
    #[cfg(target_os = "linux")]
    {
        let force_wayland = std::env::var("OLLIN_BACKEND")
            .map(|v| v.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false);
        let has_x11 = std::env::var("DISPLAY")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
        if !force_wayland && has_x11 {
            use winit::platform::x11::EventLoopBuilderExtX11;
            builder.with_x11();
        }
    }
    let event_loop = builder
        .build()
        .or_else(|_| EventLoop::<AppEvent>::with_user_event().build())
        .expect("No se pudo crear el event loop");
    let proxy = event_loop.create_proxy();

    let engine = SourceEngine::new(config_path.clone(), proxy.clone())
        .expect("No se pudo inicializar el motor de fuentes");

    let mut app = TickerApp {
        config_path,
        config: initial_config,
        engine,
        renderer: TextRenderer::new(),
        tray: None,
        proxy,
        bars: HashMap::new(),
        window_to_bar: HashMap::new(),
        visible_bars: HashMap::new(),
        global_paused: false,
        initialized: false,
        last_tick: Instant::now(),
    };

    if let Err(err) = event_loop.run_app(&mut app) {
        eprintln!("[Ollin] Error en event loop: {err}");
    }
}
