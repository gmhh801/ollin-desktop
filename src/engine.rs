use crate::config::{
    load_config, resolve_relative_path, AppConfig, LocationConfig, SourceConfig,
};
use crate::presets::presets_dir;
use crate::sources::{fetch_source, TickerItem};
use crate::AppEvent;
use notify::{Event, EventKind, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{mpsc, watch, RwLock};
use winit::event_loop::EventLoopProxy;

pub struct SourceEngine {
    rt: Runtime,
    http_client: reqwest::Client,
    config_path: PathBuf,
    gen_tx: watch::Sender<u64>,
    generation: u64,
    source_items: Arc<RwLock<HashMap<String, Vec<Vec<TickerItem>>>>>,
    ignore_reload_until: Arc<Mutex<Option<Instant>>>,
    proxy: EventLoopProxy<AppEvent>,
}

impl SourceEngine {
    pub fn new(config_path: PathBuf, proxy: EventLoopProxy<AppEvent>) -> Result<Self, String> {
        // Solo 2 hilos livianos para red y vigilancia de archivos
        let rt = Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| format!("No se pudo iniciar runtime Tokio: {e}"))?;

        let http_client = reqwest::Client::builder()
            .user_agent("OllinDesktop/0.2")
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| format!("No se pudo inicializar cliente HTTP: {e}"))?;

        let (gen_tx, _) = watch::channel(0u64);

        Ok(Self {
            rt,
            http_client,
            config_path,
            gen_tx,
            generation: 0,
            source_items: Arc::new(RwLock::new(HashMap::new())),
            ignore_reload_until: Arc::new(Mutex::new(None)),
            proxy,
        })
    }

    /// Evita que el watcher dispare una recarga completa justo después de que la propia app
    /// guarde el nuevo orden o posición de las barras en `config.toml`.
    pub fn suppress_config_reload_for(&self, duration: Duration) {
        if let Ok(mut guard) = self.ignore_reload_until.lock() {
            *guard = Some(Instant::now() + duration);
        }
    }

    /// Inicia (o reinicia) los lectores RSS y watchers `.txt` para la configuración actual.
    pub fn start_for_config(&mut self, config: &AppConfig) {
        self.generation += 1;
        let current_gen = self.generation;
        self.gen_tx.send_replace(current_gen);

        let mut initial_slots = HashMap::new();
        for bar in &config.bars {
            initial_slots.insert(bar.id.clone(), vec![Vec::new(); bar.sources.len()]);
        }

        let source_items = self.source_items.clone();
        self.rt.block_on(async {
            let mut guard = source_items.write().await;
            *guard = initial_slots;
        });

        let default_refresh = config.general.default_refresh_secs.max(15);
        let location = config.location.clone();

        for bar in &config.bars {
            for (source_idx, source) in bar.sources.iter().cloned().enumerate() {
                let client = self.http_client.clone();
                let cfg_path = self.config_path.clone();
                let loc_clone = location.clone();
                let bar_langs = bar.langs.clone();
                let bar_id = bar.id.clone();
                let slots_ref = self.source_items.clone();
                let proxy = self.proxy.clone();
                let mut gen_rx = self.gen_tx.subscribe();

                match source {
                    SourceConfig::Rss { refresh_secs, .. }
                    | SourceConfig::DailyGospel { refresh_secs, .. } => {
                        let interval = refresh_secs.unwrap_or(default_refresh).max(15);
                        self.rt.spawn(async move {
                            loop {
                                update_source(
                                    &client,
                                    &cfg_path,
                                    loc_clone.as_ref(),
                                    &bar_langs,
                                    &bar_id,
                                    source_idx,
                                    &source,
                                    &slots_ref,
                                    &proxy,
                                    &gen_rx,
                                    current_gen,
                                )
                                .await;

                                tokio::select! {
                                    _ = tokio::time::sleep(Duration::from_secs(interval)) => {}
                                    res = gen_rx.changed() => {
                                        if res.is_err() || *gen_rx.borrow() != current_gen {
                                            break;
                                        }
                                    }
                                }
                            }
                        });
                    }
                    SourceConfig::Astronomy { refresh_secs, .. }
                    | SourceConfig::Liturgy { refresh_secs, .. }
                    | SourceConfig::Calendar { refresh_secs, .. }
                    | SourceConfig::Observances { refresh_secs, .. } => {
                        let interval = refresh_secs.unwrap_or(60).max(10);
                        self.rt.spawn(async move {
                            loop {
                                update_source(
                                    &client,
                                    &cfg_path,
                                    loc_clone.as_ref(),
                                    &bar_langs,
                                    &bar_id,
                                    source_idx,
                                    &source,
                                    &slots_ref,
                                    &proxy,
                                    &gen_rx,
                                    current_gen,
                                )
                                .await;

                                tokio::select! {
                                    _ = tokio::time::sleep(Duration::from_secs(interval)) => {}
                                    res = gen_rx.changed() => {
                                        if res.is_err() || *gen_rx.borrow() != current_gen {
                                            break;
                                        }
                                    }
                                }
                            }
                        });
                    }
                    SourceConfig::TextFile { ref path, .. } => {
                        let resolved = resolve_relative_path(&cfg_path, path);
                        self.rt.spawn(async move {
                            update_source(
                                &client,
                                &cfg_path,
                                loc_clone.as_ref(),
                                &bar_langs,
                                &bar_id,
                                source_idx,
                                &source,
                                &slots_ref,
                                &proxy,
                                &gen_rx,
                                current_gen,
                            )
                            .await;

                            let watch_dir = resolved
                                .parent()
                                .filter(|p| !p.as_os_str().is_empty())
                                .map(PathBuf::from)
                                .unwrap_or_else(|| PathBuf::from("."));
                            let target_name = resolved.file_name().map(|n| n.to_os_string());

                            let (tx, mut rx) = mpsc::unbounded_channel::<()>();
                            let watcher_res =
                                notify::recommended_watcher(move |res: notify::Result<Event>| {
                                    if let Ok(event) = res {
                                        let relevant = matches!(
                                            event.kind,
                                            EventKind::Create(_)
                                                | EventKind::Modify(_)
                                                | EventKind::Remove(_)
                                                | EventKind::Any
                                        );
                                        if relevant {
                                            let matches_file = match &target_name {
                                                Some(expected) => event.paths.iter().any(|p| {
                                                    p.file_name() == Some(expected.as_os_str())
                                                }),
                                                None => true,
                                            };
                                            if matches_file {
                                                let _ = tx.send(());
                                            }
                                        }
                                    }
                                });

                            let _watcher = match watcher_res {
                                Ok(mut w) => {
                                    if let Err(e) =
                                        w.watch(&watch_dir, RecursiveMode::NonRecursive)
                                    {
                                        eprintln!(
                                            "[Ollin] No se pudo vigilar {}: {e}",
                                            watch_dir.display()
                                        );
                                    }
                                    Some(w)
                                }
                                Err(e) => {
                                    eprintln!("[Ollin] Error creando watcher de texto: {e}");
                                    None
                                }
                            };

                            loop {
                                tokio::select! {
                                    Some(()) = rx.recv() => {
                                        tokio::time::sleep(Duration::from_millis(150)).await;
                                        while rx.try_recv().is_ok() {}
                                        update_source(
                                            &client,
                                            &cfg_path,
                                            loc_clone.as_ref(),
                                            &bar_langs,
                                            &bar_id,
                                            source_idx,
                                            &source,
                                            &slots_ref,
                                            &proxy,
                                            &gen_rx,
                                            current_gen,
                                        )
                                        .await;
                                    }
                                    res = gen_rx.changed() => {
                                        if res.is_err() || *gen_rx.borrow() != current_gen {
                                            break;
                                        }
                                    }
                                }
                            }
                        });
                    }
                }
            }
        }
    }

    /// Vigila `config.toml` y la carpeta `presets/` para aplicar cambios automáticamente.
    pub fn spawn_config_watcher(&self) {
        let cfg_path = self.config_path.clone();
        let proxy = self.proxy.clone();
        let ignore_until = self.ignore_reload_until.clone();

        let watch_dir = cfg_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let p_dir = presets_dir(&cfg_path);
        let d_dir = watch_dir.join("data");
        let target_name = cfg_path.file_name().map(|n| n.to_os_string());

        self.rt.spawn(async move {
            let (tx, mut rx) = mpsc::unbounded_channel::<()>();
            let p_dir_cb = p_dir.clone();
            let d_dir_cb = d_dir.clone();
            let watcher_res = notify::recommended_watcher(move |res: notify::Result<Event>| {
                if let Ok(event) = res {
                    let relevant = matches!(
                        event.kind,
                        EventKind::Create(_)
                            | EventKind::Modify(_)
                            | EventKind::Remove(_)
                            | EventKind::Any
                    );
                    if relevant {
                        let matches_config = match &target_name {
                            Some(expected) => event
                                .paths
                                .iter()
                                .any(|p| p.file_name() == Some(expected.as_os_str())),
                            None => true,
                        };
                        let matches_preset_or_data = event.paths.iter().any(|p| {
                            (p.starts_with(&p_dir_cb) || p.starts_with(&d_dir_cb))
                                && p.extension().and_then(|e| e.to_str()) == Some("toml")
                        });
                        if matches_config || matches_preset_or_data {
                            let _ = tx.send(());
                        }
                    }
                }
            });

            let _watcher = match watcher_res {
                Ok(mut w) => {
                    if let Err(e) = w.watch(&watch_dir, RecursiveMode::NonRecursive) {
                        eprintln!(
                            "[Ollin] No se pudo vigilar {}: {e}",
                            watch_dir.display()
                        );
                    }
                    if p_dir.exists() {
                        let _ = w.watch(&p_dir, RecursiveMode::NonRecursive);
                    }
                    if d_dir.exists() {
                        let _ = w.watch(&d_dir, RecursiveMode::NonRecursive);
                    }
                    Some(w)
                }
                Err(e) => {
                    eprintln!("[Ollin] Error iniciando watcher de config: {e}");
                    None
                }
            };

            while rx.recv().await.is_some() {
                tokio::time::sleep(Duration::from_millis(300)).await;
                while rx.try_recv().is_ok() {}
                if let Ok(guard) = ignore_until.lock() {
                    if let Some(until) = *guard {
                        if Instant::now() < until {
                            continue;
                        }
                    }
                }
                println!("[Ollin] Detectado cambio en config.toml, recargando...");
                match load_config(&cfg_path) {
                    Ok(new_cfg) => {
                        let _ = proxy.send_event(AppEvent::ConfigReloaded(new_cfg));
                    }
                    Err(err) => {
                        eprintln!("[Ollin] Error recargando config.toml: {err}");
                    }
                }
            }
        });
    }

    pub fn trigger_manual_reload(&self) {
        match load_config(&self.config_path) {
            Ok(new_cfg) => {
                let _ = self.proxy.send_event(AppEvent::ConfigReloaded(new_cfg));
            }
            Err(err) => {
                eprintln!("[Ollin] Error en recarga manual: {err}");
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn update_source(
    client: &reqwest::Client,
    config_path: &Path,
    location: Option<&LocationConfig>,
    bar_langs: &[String],
    bar_id: &str,
    source_idx: usize,
    source: &SourceConfig,
    slots_ref: &Arc<RwLock<HashMap<String, Vec<Vec<TickerItem>>>>>,
    proxy: &EventLoopProxy<AppEvent>,
    gen_rx: &watch::Receiver<u64>,
    expected_gen: u64,
) {
    match fetch_source(source, config_path, location, bar_langs, client).await {
        Ok(result) => {
            if *gen_rx.borrow() != expected_gen {
                return;
            }
            let combined = {
                let mut guard = slots_ref.write().await;
                if let Some(slots) = guard.get_mut(bar_id) {
                    if let Some(slot) = slots.get_mut(source_idx) {
                        *slot = result.items;
                    }
                    slots.iter().flatten().cloned().collect::<Vec<_>>()
                } else {
                    return;
                }
            };
            let _ = proxy.send_event(AppEvent::BarItemsUpdated {
                bar_id: bar_id.to_string(),
                items: combined,
                accent_color: result.accent_color,
            });
        }
        Err(err) => {
            eprintln!("[Ollin] [{bar_id}] {err}");
        }
    }
}
