use crate::config::WindowLayer;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes};

/// Asigna identidad de ventana consistente (`app_id` en Wayland y `WM_CLASS` + tipo `Utility` en X11)
/// para facilitar reglas de exclusión en gestores de ventanas en mosaico (*tiling WMs*).
pub fn apply_window_identity(attrs: WindowAttributes, instance: &str) -> WindowAttributes {
    #[cfg(target_os = "linux")]
    {
        use winit::platform::wayland::WindowAttributesExtWayland;
        use winit::platform::x11::{WindowAttributesExtX11, WindowType};

        let attrs = WindowAttributesExtWayland::with_name(attrs, "ollin-desktop", instance);
        WindowAttributesExtX11::with_name(attrs, "ollin-desktop", instance)
            .with_x11_window_type(vec![WindowType::Utility])
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = instance;
        attrs
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ScreenWorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Obtiene el área útil de la pantalla principal excluyendo paneles/barras del sistema.
pub fn get_work_area(event_loop: &ActiveEventLoop) -> ScreenWorkArea {
    #[cfg(target_os = "linux")]
    if let Some(area) = get_work_area_x11() {
        return area;
    }

    if let Some(monitor) = event_loop
        .primary_monitor()
        .or_else(|| event_loop.available_monitors().next())
    {
        let scale = monitor.scale_factor().max(0.5);
        let pos = monitor.position();
        let size = monitor.size();
        return ScreenWorkArea {
            x: (pos.x as f64 / scale).round() as i32,
            y: (pos.y as f64 / scale).round() as i32,
            width: (size.width as f64 / scale).round().max(320.0) as u32,
            height: (size.height as f64 / scale).round().max(240.0) as u32,
        };
    }

    ScreenWorkArea {
        x: 0,
        y: 0,
        width: 1280,
        height: 720,
    }
}

/// En Linux X11, consulta si el botón primario del mouse sigue presionado (para saber
/// exactamente cuándo el usuario suelta una barra arrastrada por el gestor de ventanas).
/// En otras plataformas devuelve `None` para usar el debounce temporal.
pub fn is_primary_mouse_down() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{ConnectionExt, KeyButMask};

        let (conn, screen_num) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen_num)?.root;
        let reply = conn.query_pointer(root).ok()?.reply().ok()?;
        Some(reply.mask.contains(KeyButMask::BUTTON1))
    }

    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Aplica propiedades específicas de plataforma (opacidad, omitir barra de tareas,
/// nivel de profundidad EWMH y presencia en todas las áreas de trabajo en X11).
/// `already_mapped`: `false` justo al crear la ventana, `true` en recargas o tras mapear.
pub fn configure_native_window(
    window: &Window,
    layer: WindowLayer,
    opacity: f64,
    sticky: bool,
    already_mapped: bool,
) {
    #[cfg(target_os = "linux")]
    configure_x11_window(window, layer, opacity, sticky, already_mapped);

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (window, layer, opacity, sticky, already_mapped);
    }
}

#[cfg(target_os = "linux")]
fn get_work_area_x11() -> Option<ScreenWorkArea> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};

    let (conn, screen_num) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen_num)?.root;
    let atom = conn.intern_atom(false, b"_NET_WORKAREA").ok()?.reply().ok()?.atom;
    let reply = conn
        .get_property(false, root, atom, AtomEnum::CARDINAL, 0, 4)
        .ok()?
        .reply()
        .ok()?;

    let mut vals = reply.value32()?;
    let x = vals.next()? as i32;
    let y = vals.next()? as i32;
    let width = vals.next()?;
    let height = vals.next()?;

    if width >= 320 && height >= 200 {
        Some(ScreenWorkArea {
            x,
            y,
            width,
            height,
        })
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn configure_x11_window(
    window: &Window,
    layer: WindowLayer,
    opacity: f64,
    sticky: bool,
    already_mapped: bool,
) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, EventMask, PropMode,
        StackMode,
    };
    use x11rb::wrapper::ConnectionExt as WrapperExt;

    let xid = match window.window_handle().ok().map(|h| h.as_raw()) {
        Some(RawWindowHandle::Xlib(h)) => h.window as u32,
        Some(RawWindowHandle::Xcb(h)) => h.window.get(),
        _ => return,
    };

    let Ok((conn, screen_num)) = x11rb::connect(None) else {
        return;
    };
    let Some(screen) = conn.setup().roots.get(screen_num) else {
        return;
    };
    let root = screen.root;

    let intern = |name: &[u8]| -> Option<u32> {
        conn.intern_atom(false, name).ok()?.reply().ok().map(|r| r.atom)
    };

    // 1. Opacidad nativa por compositor (_NET_WM_WINDOW_OPACITY)
    if let Some(opacity_atom) = intern(b"_NET_WM_WINDOW_OPACITY") {
        let val = (opacity.clamp(0.1, 1.0) * (u32::MAX as f64)).round() as u32;
        let _ = conn.change_property32(
            PropMode::REPLACE,
            xid,
            opacity_atom,
            AtomEnum::CARDINAL,
            &[val],
        );
    }

    // 2. Estados EWMH: skip taskbar/pager + profundidad (below/above) + sticky
    // Nota EWMH: solo escribimos la propiedad directamente antes de mapear (`!already_mapped`);
    // en ventanas ya mapeadas enviamos ClientMessage al WM (xfwm4) para que reordene en vivo.
    if let (
        Some(wm_state),
        Some(skip_tb),
        Some(skip_pg),
        Some(below),
        Some(above),
        Some(sticky_atom),
    ) = (
        intern(b"_NET_WM_STATE"),
        intern(b"_NET_WM_STATE_SKIP_TASKBAR"),
        intern(b"_NET_WM_STATE_SKIP_PAGER"),
        intern(b"_NET_WM_STATE_BELOW"),
        intern(b"_NET_WM_STATE_ABOVE"),
        intern(b"_NET_WM_STATE_STICKY"),
    ) {
        if !already_mapped {
            let mut states = vec![skip_tb, skip_pg];
            match layer {
                WindowLayer::Bottom => states.push(below),
                WindowLayer::Top => states.push(above),
                WindowLayer::Normal => {}
            }
            if sticky {
                states.push(sticky_atom);
            }
            let _ = conn.change_property32(
                PropMode::REPLACE,
                xid,
                wm_state,
                AtomEnum::ATOM,
                &states,
            );
        }

        let send_state = |action: u32, a1: u32, a2: u32| {
            let ev = ClientMessageEvent::new(32, xid, wm_state, [action, a1, a2, 1, 0]);
            let _ = conn.send_event(
                false,
                root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                ev,
            );
        };

        // 1 = _NET_WM_STATE_ADD, 0 = _NET_WM_STATE_REMOVE
        send_state(1, skip_tb, skip_pg);
        send_state(if sticky { 1 } else { 0 }, sticky_atom, 0);

        match layer {
            WindowLayer::Bottom => {
                send_state(0, above, 0);
                send_state(1, below, 0);
                let _ = conn.configure_window(
                    xid,
                    &ConfigureWindowAux::new().stack_mode(StackMode::BELOW),
                );
            }
            WindowLayer::Top => {
                send_state(0, below, 0);
                send_state(1, above, 0);
                let _ = conn.configure_window(
                    xid,
                    &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
                );
            }
            WindowLayer::Normal => {
                send_state(0, below, above);
            }
        }
    }

    // 3. Seguimiento en todas las áreas de trabajo (_NET_WM_DESKTOP = 0xFFFFFFFF)
    if let Some(wm_desktop) = intern(b"_NET_WM_DESKTOP") {
        let target_desktop: u32 = if sticky {
            0xFFFF_FFFF
        } else {
            intern(b"_NET_CURRENT_DESKTOP")
                .and_then(|cur_atom| {
                    conn.get_property(false, root, cur_atom, AtomEnum::CARDINAL, 0, 1)
                        .ok()?
                        .reply()
                        .ok()?
                        .value32()?
                        .next()
                })
                .unwrap_or(0)
        };

        if !already_mapped {
            let _ = conn.change_property32(
                PropMode::REPLACE,
                xid,
                wm_desktop,
                AtomEnum::CARDINAL,
                &[target_desktop],
            );
        }

        let ev = ClientMessageEvent::new(32, xid, wm_desktop, [target_desktop, 1, 0, 0, 0]);
        let _ = conn.send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            ev,
        );
    }

    let _ = conn.flush();
}
