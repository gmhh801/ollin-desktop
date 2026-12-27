<p align="center">
  <img src="assets/logo.jpg" alt="Ollin Desktop — logotipo (monitor + glifo Ollin)" width="220" />
</p>

<p align="center">
  <a href="https://doi.org/10.5281/zenodo.25675986"><img src="https://zenodo.org/badge/DOI/10.5281/zenodo.25675986.svg" alt="DOI 10.5281/zenodo.25675986" /></a>
</p>

# Ollin Desktop

> *Ollin* (del náhuatl *Nahui Ollin*, «Cuatro Movimiento»): el movimiento perpetuo de los ciclos del tiempo y del cosmos sobre tu escritorio.

**Ollin Desktop** es una aplicación **ultra-liviana** y multiplataforma de barras flotantes tipo *ticker* para el escritorio, escrita **100 % en Rust nativo** (`winit` + `softbuffer` + `cosmic-text` + `tray-icon`), **sin WebView, sin Electron, sin GTK y sin Node.js**.

Además de feeds RSS y archivos de texto locales con recarga instantánea, incluye **8 presets cíclicos listos para usar** (en su mayoría 100 % offline) que calculan y despliegan en tiempo real ciclos astronómicos, calendarios históricos y litúrgicos, y efemérides internacionales.

---

## Características principales

- **Ultra-liviano en RAM y CPU**: pre-renderiza la tira de texto con fuentes nativas del sistema (`cosmic-text`) y en cada cuadro solo copia a memoria la franja visible (`~15–30 MB` de RAM total y uso mínimo de CPU; `0 %` en pausa).
- **Múltiples barras independientes y sincronizadas**:
  - `dock`: `"top"` (borde superior), `"bottom"` (borde inferior) o `"floating"` (posición libre `x`/`y`).
  - `layer`: `"bottom"` (detrás de las ventanas), `"normal"` o `"top"` (siempre encima).
  - `sync_group`: sincroniza el desplazamiento de varias barras paralelas (por ejemplo, la misma lectura o salmo en **español, latín y griego** al mismo ritmo).
  - Apilamiento automático sin solaparse respetando paneles del sistema.
- **Interacción directa**:
  - Pausa opcional al pasar el cursor (`pause_on_hover`).
  - Enlaces clicables que abren directamente en el navegador predeterminado.
  - Arrastra cualquier barra flotante desde el asa izquierda (`⋮⋮`).
- **Bandeja del sistema (System Tray)** para mostrar/ocultar barras o cambiar presets al vuelo, más **hot-reload** automático al guardar `config.toml`.

---

## Fuentes y presets incluidos (`presets/`)

| Preset | Modo | Descripción |
| --- | --- | --- |
| `tonalpohualli` | 100 % offline | **Tonalpohualli** mexica (260 días) y **Xiuhpohualli** (365 días) según la correlación de Alfonso Caso: tonalli del día, trecena, rumbo cósmico, *Yohualtecuhtli* y veintena. |
| `astronomia` | 100 % offline | **Ciclo astronómico en tiempo real**: Sol, fase lunar, planetas clásicos, estaciones, Día Juliano y efemérides locales según `[location]`. |
| `liturgia_horas` | 100 % offline | **Liturgia de las Horas** multilingüe (`es`, `la` Vulgata, `el` Septuaginta LXX/NT): detecta tiempo litúrgico, semana del Salterio (I–IV), hora canónica y color litúrgico automático. |
| `evangelio` | Online + caché 24 h | **Evangelio y lecturas del día** (vía Evangelizo) con caché local en `data/cache/` para lectura sin conexión. |
| `santoral` | 100 % offline | **Santoral católico**, fiestas móviles calculadas por Pascua, color litúrgico y celebraciones locales personalizables en `data/santoral.toml`. |
| `hebreo` | 100 % offline | **Calendario hebreo** lunisolar (ciclo metónico y reglas *Dechiyot*), festividades, Cuenta del Ómer y próximo Shabat (`he` / `es`). |
| `islamico` | 100 % offline | **Calendario islámico (Hijri)**, festividades y horas de oración (*Salat*: Fayr, Dhuhr, Asr, Magrib, Isha) calculadas para `[location]` (`ar` / `es`). |
| `onu` | 100 % offline | **Días y semanas internacionales de la ONU** (editable en `data/onu.toml`) con enlaces directos a `un.org`. |

### Fuentes genéricas
- **`rss`**: feeds RSS 1.0/2.0 y Atom con intervalo de refresco configurable.
- **`text_file`**: archivos `.txt` locales (una línea por ítem, comentarios con `#`, enlace opcional `Texto | https://url`) con actualización instantánea al guardar.

---

## Requisitos

Solo necesitas el *toolchain* de **Rust** (`rustc` + `cargo`):

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

*(En Linux no requiere WebKitGTK ni Node.js; usa X11/Wayland y D-Bus StatusNotifierItem nativos).*

---

## Compilación y ejecución

Compilar y ejecutar en modo optimizado (*release*, recomendado):

```bash
cargo run --release
```

O compilar el binario independiente (`target/release/ollin-desktop`):

```bash
cargo build --release
./target/release/ollin-desktop
```

---

## Configuración (`config.toml`)

Al arrancar, Ollin Desktop busca `config.toml` en el siguiente orden:
1. Variable de entorno `OLLIN_DESKTOP_CONFIG` *(también acepta `NEWS_TICKERS_CONFIG` por compatibilidad)*
2. `./config.toml` en el directorio actual
3. Directorio de configuración del usuario (`~/.config/ollin-desktop/config.toml`)

Ejemplo activando un preset y una barra RSS/texto:

```toml
[general]
default_refresh_secs = 300
bar_gap = 1.0
pause_on_hover = false

[location]
name = "Santo Domingo"
lat = 18.4861
lon = -69.9312

[[bars]]
preset = "tonalpohualli"
dock = "top"

[[bars]]
id = "liturgia_es"
preset = "liturgia_horas"
dock = "top"
langs = ["es"]
sync_group = "liturgia"

[[bars]]
id = "liturgia_la"
preset = "liturgia_horas"
dock = "top"
langs = ["la"]
sync_group = "liturgia"
```

### Formato de archivos `.txt`

```text
# Las líneas que empiezan con # son comentarios y se ignoran
Recordatorio simple sin enlace
Artículo con enlace clicable | https://ejemplo.com/articulo
```

---

## Gestores de ventanas en mosaico (*Tiling WMs*) y Wayland

Cada barra de Ollin Desktop declara explícitamente la clase / `app_id` **`ollin-desktop`** (y tipo `Utility` en X11) para facilitar su exclusión en gestores de ventanas autoajustables.

- **Sesiones Linux Wayland (KDE Plasma, Hyprland, Sway, etc.):** mientras no haya soporte nativo de `wlr-layer-shell`, Ollin Desktop prefiere automáticamente **X11 / XWayland** (si `DISPLAY` está disponible) para que funcionen el posicionamiento exacto en bordes, la opacidad nativa, el apilamiento y omitir la barra de tareas. Si deseas forzar Wayland puro, ejecuta:
  ```bash
  OLLIN_BACKEND=wayland ./target/release/ollin-desktop
  ```
- **Reglas de exclusión en *tiling WMs*:**
  - **KDE Plasma + Krohnkite:** añade `ollin-desktop` en la lista de clases ignoradas o flotantes (*Ignore classes* / *Floating classes*) en la configuración del script Krohnkite.
  - **Hyprland:**
    ```ini
    windowrulev2 = float, class:^(ollin-desktop)$
    ```
  - **Sway:**
    ```ini
    for_window [app_id="ollin-desktop"] floating enable
    ```
  - **i3:**
    ```ini
    for_window [class="ollin-desktop"] floating enable
    ```

*(Hoja de ruta: añadir soporte nativo `zwlr_layer_shell_v1` en Wayland para anclar las barras al borde sin necesidad de reglas manuales).*

---

## Estructura del proyecto

- `src/main.rs`: bucle de eventos multi-ventana (`winit`), interacción de ratón, grupos sincronizados y temporizador de animación.
- `src/renderer.rs`: motor 2D nativo con `cosmic-text` (pre-render de tira, insignias, color litúrgico y *hit-testing*).
- `src/platform.rs`: área útil de pantalla (`_NET_WORKAREA`), opacidad nativa, *skip taskbar* y capas en X11/multiplataforma.
- `src/tray.rs`: ícono y menú en la bandeja del sistema (`tray-icon` + KSNI).
- `src/engine.rs`: runtime Tokio ligero, polling RSS y vigilancia de archivos (`notify`).
- `src/config.rs` y `src/presets.rs`: esquema TOML y cargador de presets.
- `src/sources/`: módulos de fuentes (`rss`, `text_file`, `astronomy`, `calendars`, `liturgy`, `gospel`, `observances`).
- `presets/` y `data/`: definiciones TOML y bases de datos locales (Salterio, Santoral, efemérides ONU).

---

## Licencia

Este proyecto se distribuye bajo la licencia **GNU General Public License v3.0 o posterior (GPL-3.0-or-later)**. Consulta el archivo [LICENSE](LICENSE) para más detalles.
