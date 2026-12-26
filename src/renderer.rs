use crate::config::BarConfig;
use crate::sources::TickerItem;
use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};

/// Ancho del asa izquierda fija (punto de estado + ícono ⋮⋮ para arrastrar).
pub const HANDLE_WIDTH: u32 = 24;

#[derive(Debug, Clone)]
pub struct ItemHitbox {
    pub x_start: usize,
    pub x_end: usize,
    pub url: String,
}

pub struct TickerStrip {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
    pub hitboxes: Vec<ItemHitbox>,
    pub is_empty: bool,
}

pub struct TextRenderer {
    font_system: FontSystem,
    swash_cache: SwashCache,
}

impl TextRenderer {
    pub fn new() -> Self {
        Self {
            font_system: FontSystem::new(),
            swash_cache: SwashCache::new(),
        }
    }

    /// Mide el ancho natural en píxeles de cada ítem (badge + texto + separador)
    /// para alinear columnas en barras pertenecientes al mismo `sync_group`.
    pub fn measure_item_widths(
        &mut self,
        config: &BarConfig,
        items: &[TickerItem],
        bar_height: u32,
    ) -> Vec<usize> {
        let h = bar_height.max(12) as usize;
        let font_size = config.font_size.max(10) as f32;
        let line_height = (h as f32).max(font_size);
        let badge_font_size = (font_size * 0.72).max(9.0);
        let badge_line_height = (h.saturating_sub(2) as f32).max(badge_font_size);
        let badge_pad_x: usize = 4;
        let gap_after_badge: usize = 6;

        let sep_buf = self.shape_single_line(
            &config.separator,
            font_size,
            line_height,
            Attrs::new().family(Family::SansSerif),
        );
        let sep_w = measure_buffer_width(&sep_buf).max(14);

        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let badge_box_w = if !item.source_name.is_empty() {
                let buf = self.shape_single_line(
                    &item.source_name,
                    badge_font_size,
                    badge_line_height,
                    Attrs::new()
                        .family(Family::SansSerif)
                        .weight(Weight::SEMIBOLD),
                );
                measure_buffer_width(&buf) + badge_pad_x * 2
            } else {
                0
            };

            let title_buf = self.shape_single_line(
                &item.title,
                font_size,
                line_height,
                Attrs::new().family(Family::SansSerif),
            );
            let title_w = measure_buffer_width(&title_buf);

            let item_w = if badge_box_w > 0 {
                badge_box_w + gap_after_badge + title_w
            } else {
                title_w
            };
            out.push(item_w + sep_w);
        }
        out
    }

    /// Pre-renderiza toda la tira de ítems de una barra a un buffer 2D en memoria.
    /// Solo se ejecuta cuando cambian los ítems o la configuración; los frames de
    /// animación únicamente copian slices de memoria (uso mínimo de CPU).
    pub fn build_strip(
        &mut self,
        config: &BarConfig,
        items: &[TickerItem],
        viewport_width: u32,
        bar_height: u32,
    ) -> TickerStrip {
        self.build_strip_aligned(config, items, viewport_width, bar_height, None)
    }

    /// Igual que `build_strip`, pero acepta anchos de columna `slot_widths` para
    /// mantener traducciones paralelas (`sync_group`) perfectamente alineadas al píxel.
    pub fn build_strip_aligned(
        &mut self,
        config: &BarConfig,
        items: &[TickerItem],
        viewport_width: u32,
        bar_height: u32,
        slot_widths: Option<&[usize]>,
    ) -> TickerStrip {
        let h = bar_height.max(12) as usize;
        let bg = parse_hex_rgb(&config.background, (17, 19, 24));
        let fg = parse_hex_rgb(&config.text_color, (240, 242, 245));
        let accent = parse_hex_rgb(&config.accent_color, (59, 130, 246));
        let bg_u32 = rgb_to_u32(bg.0, bg.1, bg.2);

        let font_size = config.font_size.max(10) as f32;
        let line_height = (h as f32).max(font_size);
        let badge_font_size = (font_size * 0.72).max(9.0);
        let badge_line_height = (h.saturating_sub(2) as f32).max(badge_font_size);

        let min_width = (viewport_width.max(100)) as usize;

        if items.is_empty() {
            let msg = format!("Esperando fuentes para \"{}\"…", config.id);
            let mut pixels = vec![bg_u32; min_width * h];
            let mut buf = self.shape_single_line(
                &msg,
                font_size,
                line_height,
                Attrs::new().family(Family::SansSerif),
            );
            let dim_fg = blend_rgb(bg, fg, 165);
            self.draw_buffer(
                &mut buf,
                &mut pixels,
                min_width,
                h,
                14,
                0,
                Color::rgb(dim_fg.0, dim_fg.1, dim_fg.2),
            );
            return TickerStrip {
                width: min_width,
                height: h,
                pixels,
                hitboxes: Vec::new(),
                is_empty: true,
            };
        }

        // 1. Medir todos los elementos para calcular el ancho exacto de un ciclo
        struct MeasuredItem {
            badge_buf: Option<Buffer>,
            badge_text_w: usize,
            badge_box_w: usize,
            title_buf: Buffer,
            title_w: usize,
            sep_buf: Buffer,
            sep_w: usize,
            slot_w: usize,
            url: Option<String>,
        }

        let mut measured = Vec::with_capacity(items.len());
        let mut single_cycle_w: usize = 0;
        let badge_pad_x: usize = 4;
        let gap_after_badge: usize = 6;

        for (idx, item) in items.iter().enumerate() {
            let (badge_buf, badge_text_w, badge_box_w) = if !item.source_name.is_empty() {
                let buf = self.shape_single_line(
                    &item.source_name,
                    badge_font_size,
                    badge_line_height,
                    Attrs::new()
                        .family(Family::SansSerif)
                        .weight(Weight::SEMIBOLD),
                );
                let tw = measure_buffer_width(&buf);
                let bw = tw + badge_pad_x * 2;
                (Some(buf), tw, bw)
            } else {
                (None, 0, 0)
            };

            let title_buf = self.shape_single_line(
                &item.title,
                font_size,
                line_height,
                Attrs::new().family(Family::SansSerif),
            );
            let title_w = measure_buffer_width(&title_buf);

            let sep_buf = self.shape_single_line(
                &config.separator,
                font_size,
                line_height,
                Attrs::new().family(Family::SansSerif),
            );
            let sep_w = measure_buffer_width(&sep_buf).max(14);

            let item_w = if badge_box_w > 0 {
                badge_box_w + gap_after_badge + title_w
            } else {
                title_w
            };
            let natural_w = item_w + sep_w;
            let slot_w = slot_widths
                .and_then(|sw| sw.get(idx).copied())
                .map(|w| w.max(natural_w))
                .unwrap_or(natural_w);
            single_cycle_w += slot_w;

            measured.push(MeasuredItem {
                badge_buf,
                badge_text_w,
                badge_box_w,
                title_buf,
                title_w,
                sep_buf,
                sep_w,
                slot_w,
                url: item.url.clone(),
            });
        }

        if single_cycle_w == 0 {
            single_cycle_w = min_width;
        }

        // Repetir el ciclo si es más corto que el ancho visible para evitar huecos al hacer scroll
        let repeats = ((min_width + single_cycle_w - 1) / single_cycle_w).clamp(1, 20);
        let total_w = single_cycle_w * repeats;

        let mut pixels = vec![bg_u32; total_w * h];
        let mut hitboxes = Vec::with_capacity(measured.len() * repeats);

        let badge_bg = blend_rgb(bg, accent, 56);
        let badge_border = blend_rgb(bg, accent, 115);
        let sep_color = blend_rgb(bg, fg, 115);

        let pill_top = 1usize;
        let pill_bottom = h.saturating_sub(2).max(pill_top + 1);
        let badge_text_y = pill_top as i32;

        let mut cursor_x: usize = 0;

        for _ in 0..repeats {
            for m in &mut measured {
                let item_start_x = cursor_x;

                if let Some(ref mut bbuf) = m.badge_buf {
                    draw_rounded_badge(
                        &mut pixels,
                        total_w,
                        h,
                        cursor_x,
                        pill_top,
                        m.badge_box_w,
                        pill_bottom - pill_top + 1,
                        rgb_to_u32(badge_bg.0, badge_bg.1, badge_bg.2),
                        rgb_to_u32(badge_border.0, badge_border.1, badge_border.2),
                    );
                    let text_x = (cursor_x + (m.badge_box_w - m.badge_text_w) / 2) as i32;
                    self.draw_buffer(
                        bbuf,
                        &mut pixels,
                        total_w,
                        h,
                        text_x,
                        badge_text_y,
                        Color::rgb(accent.0, accent.1, accent.2),
                    );
                    cursor_x += m.badge_box_w + gap_after_badge;
                }

                self.draw_buffer(
                    &mut m.title_buf,
                    &mut pixels,
                    total_w,
                    h,
                    cursor_x as i32,
                    0,
                    Color::rgb(fg.0, fg.1, fg.2),
                );
                cursor_x += m.title_w;

                if let Some(url) = &m.url {
                    hitboxes.push(ItemHitbox {
                        x_start: item_start_x,
                        x_end: cursor_x,
                        url: url.clone(),
                    });
                }

                let sep_x = item_start_x + m.slot_w.saturating_sub(m.sep_w);
                self.draw_buffer(
                    &mut m.sep_buf,
                    &mut pixels,
                    total_w,
                    h,
                    sep_x as i32,
                    0,
                    Color::rgb(sep_color.0, sep_color.1, sep_color.2),
                );
                cursor_x = item_start_x + m.slot_w;
            }
        }

        TickerStrip {
            width: total_w,
            height: h,
            pixels,
            hitboxes,
            is_empty: false,
        }
    }

    fn shape_single_line(
        &mut self,
        text: &str,
        font_size: f32,
        line_height: f32,
        attrs: Attrs<'_>,
    ) -> Buffer {
        let mut buffer = Buffer::new(&mut self.font_system, Metrics::new(font_size, line_height));
        buffer.set_size(&mut self.font_system, None, Some(line_height * 2.0));
        buffer.set_text(&mut self.font_system, text, attrs, Shaping::Advanced);
        buffer.shape_until_scroll(&mut self.font_system, false);
        buffer
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_buffer(
        &mut self,
        buffer: &mut Buffer,
        pixels: &mut [u32],
        stride_w: usize,
        stride_h: usize,
        origin_x: i32,
        origin_y: i32,
        color: Color,
    ) {
        buffer.draw(
            &mut self.font_system,
            &mut self.swash_cache,
            color,
            |gx, gy, _w, _h, c| {
                let a = c.a();
                if a == 0 {
                    return;
                }
                let px = origin_x + gx;
                let py = origin_y + gy;
                if px >= 0 && py >= 0 && (px as usize) < stride_w && (py as usize) < stride_h {
                    let idx = (py as usize) * stride_w + (px as usize);
                    pixels[idx] = blend_pixel(pixels[idx], c.r(), c.g(), c.b(), a);
                }
            },
        );
    }
}

/// Copia la vista actual de la barra (asa izquierda + tira desplazada + subrayado hover)
/// al framebuffer de `softbuffer`.
#[allow(clippy::too_many_arguments)]
pub fn blit_frame(
    dest: &mut [u32],
    win_w: usize,
    win_h: usize,
    config: &BarConfig,
    strip: &TickerStrip,
    offset_x: usize,
    paused_visual: bool,
    hovered_hitbox: Option<&ItemHitbox>,
) {
    if win_w == 0 || win_h == 0 || dest.len() < win_w * win_h {
        return;
    }

    let bg = parse_hex_rgb(&config.background, (17, 19, 24));
    let accent = parse_hex_rgb(&config.accent_color, (59, 130, 246));
    let bg_u32 = rgb_to_u32(bg.0, bg.1, bg.2);
    let divider_u32 = rgb_to_u32(
        blend_channel(bg.0, 255, 24),
        blend_channel(bg.1, 255, 24),
        blend_channel(bg.2, 255, 24),
    );
    let bottom_line_u32 = rgb_to_u32(
        blend_channel(bg.0, 255, 20),
        blend_channel(bg.1, 255, 20),
        blend_channel(bg.2, 255, 20),
    );

    let handle_w = (HANDLE_WIDTH as usize).min(win_w);
    let viewport_w = win_w.saturating_sub(handle_w);
    let copy_h = win_h.min(strip.height);

    // 1. Fondo del asa izquierda + copia rápida de la tira desplazada
    let eff_offset = if strip.is_empty || strip.width == 0 {
        0
    } else {
        offset_x % strip.width
    };

    for y in 0..win_h {
        let row_dst = &mut dest[y * win_w..(y + 1) * win_w];

        // Asa izquierda
        row_dst[..handle_w].fill(bg_u32);
        if handle_w > 1 {
            row_dst[handle_w - 1] = divider_u32;
        }

        // Viewport circular desde la tira pre-renderizada
        if viewport_w > 0 {
            if y < copy_h && strip.width > 0 {
                let row_src = &strip.pixels[y * strip.width..(y + 1) * strip.width];
                if strip.is_empty {
                    let n = viewport_w.min(strip.width);
                    row_dst[handle_w..handle_w + n].copy_from_slice(&row_src[..n]);
                    if n < viewport_w {
                        row_dst[handle_w + n..].fill(bg_u32);
                    }
                } else {
                    let first_part = (strip.width - eff_offset).min(viewport_w);
                    row_dst[handle_w..handle_w + first_part]
                        .copy_from_slice(&row_src[eff_offset..eff_offset + first_part]);

                    let mut written = first_part;
                    while written < viewport_w {
                        let chunk = (viewport_w - written).min(strip.width);
                        row_dst[handle_w + written..handle_w + written + chunk]
                            .copy_from_slice(&row_src[..chunk]);
                        written += chunk;
                    }
                }
            } else {
                row_dst[handle_w..].fill(bg_u32);
            }
        }
    }

    // 2. Punto de estado (acento en marcha / ámbar en pausa) y grip ⋮⋮ en el asa izquierda
    let dot_rgb = if paused_visual {
        (245u8, 158u8, 11u8)
    } else {
        accent
    };
    let cy = (win_h as f32) * 0.5;
    draw_filled_circle(dest, win_w, win_h, 7.5, cy, 2.6, dot_rgb);

    // 6 puntitos de agarre (2 columnas x 3 filas)
    let grip_rgb = blend_rgb(bg, (255, 255, 255), 115);
    let grip_u32 = rgb_to_u32(grip_rgb.0, grip_rgb.1, grip_rgb.2);
    let mid_y = (win_h / 2) as i32;
    for &dy in &[-3i32, 0, 3] {
        let py = mid_y + dy;
        if py >= 1 && (py as usize) < win_h.saturating_sub(1) {
            for &px in &[14usize, 18usize] {
                if px < handle_w.saturating_sub(1) {
                    dest[(py as usize) * win_w + px] = grip_u32;
                }
            }
        }
    }

    // 3. Subrayado en acento sobre el ítem clickeable bajo el cursor
    if let Some(hb) = hovered_hitbox {
        if !strip.is_empty && strip.width > 0 && viewport_w > 0 {
            let underline_y = win_h.saturating_sub(2);
            let accent_u32 = rgb_to_u32(accent.0, accent.1, accent.2);
            for sx in hb.x_start..hb.x_end {
                let rel = (sx + strip.width - eff_offset) % strip.width;
                if rel < viewport_w {
                    dest[underline_y * win_w + handle_w + rel] = accent_u32;
                }
            }
        }
    }

    // 4. Borde inferior sutil de 1 px
    let last_row = (win_h - 1) * win_w;
    dest[last_row..last_row + win_w].fill(bottom_line_u32);
}

fn measure_buffer_width(buffer: &Buffer) -> usize {
    buffer
        .layout_runs()
        .next()
        .map(|run| run.line_w.ceil() as usize)
        .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
fn draw_rounded_badge(
    pixels: &mut [u32],
    stride_w: usize,
    stride_h: usize,
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    fill: u32,
    border: u32,
) {
    if w < 3 || h < 3 {
        return;
    }
    for dy in 0..h {
        let py = y0 + dy;
        if py >= stride_h {
            continue;
        }
        for dx in 0..w {
            let px = x0 + dx;
            if px >= stride_w {
                continue;
            }
            let is_corner = (dx == 0 || dx == w - 1) && (dy == 0 || dy == h - 1);
            if is_corner {
                continue;
            }
            let is_edge = dx == 0 || dx == w - 1 || dy == 0 || dy == h - 1;
            pixels[py * stride_w + px] = if is_edge { border } else { fill };
        }
    }
}

fn draw_filled_circle(
    pixels: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    rgb: (u8, u8, u8),
) {
    let min_x = (cx - r - 1.0).floor().max(0.0) as usize;
    let max_x = ((cx + r + 1.0).ceil() as usize).min(w.saturating_sub(1));
    let min_y = (cy - r - 1.0).floor().max(0.0) as usize;
    let max_y = ((cy + r + 1.0).ceil() as usize).min(h.saturating_sub(1));

    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let dx = (px as f32 + 0.5) - cx;
            let dy = (py as f32 + 0.5) - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= r + 0.5 {
                let alpha = ((r + 0.5 - dist).clamp(0.0, 1.0) * 255.0) as u8;
                let idx = py * w + px;
                pixels[idx] = blend_pixel(pixels[idx], rgb.0, rgb.1, rgb.2, alpha);
            }
        }
    }
}

pub fn parse_hex_rgb(hex: &str, fallback: (u8, u8, u8)) -> (u8, u8, u8) {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 3 {
        let r = u8::from_str_radix(&clean[0..1], 16).ok().map(|v| v * 17);
        let g = u8::from_str_radix(&clean[1..2], 16).ok().map(|v| v * 17);
        let b = u8::from_str_radix(&clean[2..3], 16).ok().map(|v| v * 17);
        if let (Some(r), Some(g), Some(b)) = (r, g, b) {
            return (r, g, b);
        }
    } else if clean.len() == 6 {
        let r = u8::from_str_radix(&clean[0..2], 16).ok();
        let g = u8::from_str_radix(&clean[2..4], 16).ok();
        let b = u8::from_str_radix(&clean[4..6], 16).ok();
        if let (Some(r), Some(g), Some(b)) = (r, g, b) {
            return (r, g, b);
        }
    }
    fallback
}

#[inline]
fn rgb_to_u32(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

#[inline]
fn blend_channel(bg: u8, fg: u8, alpha: u8) -> u8 {
    let a = alpha as u16;
    let inv = 255 - a;
    ((fg as u16 * a + bg as u16 * inv + 127) / 255) as u8
}

#[inline]
fn blend_rgb(bg: (u8, u8, u8), fg: (u8, u8, u8), alpha: u8) -> (u8, u8, u8) {
    (
        blend_channel(bg.0, fg.0, alpha),
        blend_channel(bg.1, fg.1, alpha),
        blend_channel(bg.2, fg.2, alpha),
    )
}

#[inline]
fn blend_pixel(bg_u32: u32, r: u8, g: u8, b: u8, alpha: u8) -> u32 {
    if alpha == 255 {
        return rgb_to_u32(r, g, b);
    }
    let br = ((bg_u32 >> 16) & 0xFF) as u8;
    let bg = ((bg_u32 >> 8) & 0xFF) as u8;
    let bb = (bg_u32 & 0xFF) as u8;
    rgb_to_u32(
        blend_channel(br, r, alpha),
        blend_channel(bg, g, alpha),
        blend_channel(bb, b, alpha),
    )
}
