use crate::config::resolve_relative_path;
use crate::sources::{sanitize_url, SourceResult, TickerItem};
use chrono::{Datelike, Local, NaiveDate, Weekday};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Deserialize)]
struct ObservancesFile {
    #[serde(default)]
    fixed: HashMap<String, Vec<ObservanceEntry>>,
    #[serde(default)]
    movable: Vec<MovableObservance>,
    #[serde(default)]
    weeks: Vec<ObservanceWeek>,
}

#[derive(Debug, Clone, Deserialize)]
struct ObservanceEntry {
    name: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct MovableObservance {
    month: u32,
    /// "mon", "tue", "wed", "thu", "fri", "sat", "sun"
    weekday: String,
    /// 1..=5 para n-ésimo del mes, o -1 para el último del mes
    nth: i32,
    name: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct ObservanceWeek {
    start_month: u32,
    start_day: u32,
    end_month: u32,
    end_day: u32,
    name: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    url: Option<String>,
}

pub fn compute(
    config_path: &Path,
    custom_name: &str,
    raw_path: &str,
    upcoming_count: usize,
) -> Result<SourceResult, String> {
    let today = Local::now().date_naive();
    compute_for_date(config_path, custom_name, raw_path, upcoming_count, today)
}

pub fn compute_for_date(
    config_path: &Path,
    custom_name: &str,
    raw_path: &str,
    upcoming_count: usize,
    today: NaiveDate,
) -> Result<SourceResult, String> {
    let resolved = resolve_relative_path(config_path, raw_path);
    let raw = fs::read_to_string(&resolved)
        .map_err(|e| format!("Error leyendo efemérides {}: {e}", resolved.display()))?;
    let data: ObservancesFile = toml::from_str(&raw)
        .map_err(|e| format!("Error TOML en {}: {e}", resolved.display()))?;

    let badge = if custom_name.trim().is_empty() {
        "⊕ ONU".to_string()
    } else {
        custom_name.trim().to_string()
    };

    let mut items = Vec::new();
    let today_key = format!("{:02}-{:02}", today.month(), today.day());

    // 1. Fechas fijas de hoy
    if let Some(entries) = data.fixed.get(&today_key) {
        for e in entries {
            let title = format_entry("Hoy", &e.name, &e.note);
            items.push(TickerItem {
                title,
                url: e.url.as_deref().and_then(sanitize_url),
                source_name: badge.clone(),
            });
        }
    }

    // 2. Fechas móviles de hoy
    for m in &data.movable {
        if let Some(d) = resolve_movable_date(today.year(), m.month, &m.weekday, m.nth) {
            if d == today {
                items.push(TickerItem {
                    title: format_entry("Hoy", &m.name, &m.note),
                    url: m.url.as_deref().and_then(sanitize_url),
                    source_name: badge.clone(),
                });
            }
        }
    }

    // 3. Semanas internacionales activas hoy
    for w in &data.weeks {
        if let (Some(start), Some(end)) = (
            NaiveDate::from_ymd_opt(today.year(), w.start_month, w.start_day),
            NaiveDate::from_ymd_opt(today.year(), w.end_month, w.end_day),
        ) {
            if today >= start && today <= end {
                let day_num = (today - start).num_days() + 1;
                let total = (end - start).num_days() + 1;
                let prefix = format!("Semana activa ({day_num}/{total})");
                items.push(TickerItem {
                    title: format_entry(&prefix, &w.name, &w.note),
                    url: w.url.as_deref().and_then(sanitize_url),
                    source_name: format!("{badge} · Semana"),
                });
            }
        }
    }

    // 4. Próximas fechas internacionales (con cuenta regresiva en días)
    if upcoming_count > 0 {
        let mut upcoming: Vec<(i64, NaiveDate, String, Option<String>)> = Vec::new();

        for year in [today.year(), today.year() + 1] {
            for (mmdd, entries) in &data.fixed {
                let Some((m, d)) = parse_mmdd(mmdd) else {
                    continue;
                };
                let Some(date) = NaiveDate::from_ymd_opt(year, m, d) else {
                    continue;
                };
                let diff = (date - today).num_days();
                if diff > 0 {
                    for e in entries {
                        upcoming.push((
                            diff,
                            date,
                            e.name.clone(),
                            e.url.as_deref().and_then(sanitize_url),
                        ));
                    }
                }
            }

            for m in &data.movable {
                if let Some(date) = resolve_movable_date(year, m.month, &m.weekday, m.nth) {
                    let diff = (date - today).num_days();
                    if diff > 0 {
                        upcoming.push((
                            diff,
                            date,
                            m.name.clone(),
                            m.url.as_deref().and_then(sanitize_url),
                        ));
                    }
                }
            }
        }

        upcoming.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));

        let mut shown = 0usize;
        for (days, date, name, url) in upcoming {
            if shown >= upcoming_count {
                break;
            }
            let when = if days == 1 {
                format!("mañana ({:02}/{:02})", date.day(), date.month())
            } else {
                format!("en {days} d ({:02}/{:02})", date.day(), date.month())
            };
            items.push(TickerItem {
                title: format!("Próximo {when}: {name}"),
                url,
                source_name: format!("{badge} · Próximo"),
            });
            shown += 1;
        }
    }

    Ok(SourceResult {
        items,
        accent_color: None,
    })
}

fn format_entry(prefix: &str, name: &str, note: &str) -> String {
    if note.trim().is_empty() {
        format!("{prefix}: {name}")
    } else {
        format!("{prefix}: {name} — {}", note.trim())
    }
}

fn parse_mmdd(key: &str) -> Option<(u32, u32)> {
    let (m_str, d_str) = key.split_once('-')?;
    let m: u32 = m_str.trim().parse().ok()?;
    let d: u32 = d_str.trim().parse().ok()?;
    Some((m, d))
}

fn parse_weekday(raw: &str) -> Option<Weekday> {
    match raw.trim().to_lowercase().as_str() {
        "mon" | "lun" | "monday" | "lunes" => Some(Weekday::Mon),
        "tue" | "mar" | "tuesday" | "martes" => Some(Weekday::Tue),
        "wed" | "mie" | "mié" | "wednesday" | "miercoles" | "miércoles" => Some(Weekday::Wed),
        "thu" | "jue" | "thursday" | "jueves" => Some(Weekday::Thu),
        "fri" | "vie" | "friday" | "viernes" => Some(Weekday::Fri),
        "sat" | "sab" | "sáb" | "saturday" | "sabado" | "sábado" => Some(Weekday::Sat),
        "sun" | "dom" | "sunday" | "domingo" => Some(Weekday::Sun),
        _ => None,
    }
}

fn resolve_movable_date(year: i32, month: u32, weekday_str: &str, nth: i32) -> Option<NaiveDate> {
    let target_wd = parse_weekday(weekday_str)?;
    if nth == 0 {
        return None;
    }

    let mut matches = Vec::new();
    for day in 1..=31u32 {
        let Some(d) = NaiveDate::from_ymd_opt(year, month, day) else {
            break;
        };
        if d.weekday() == target_wd {
            matches.push(d);
        }
    }

    if nth > 0 {
        matches.get((nth - 1) as usize).copied()
    } else {
        let idx = matches.len().checked_sub(nth.unsigned_abs() as usize)?;
        matches.get(idx).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn un_observances_dec_22_and_movable_philosophy_day() {
        let cfg = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("config.toml");

        // 22 dic 2026 -> próximos días (27 dic Epidemias, 4 ene Braille, ...)
        let dec22 = compute_for_date(
            &cfg,
            "⊕ ONU",
            "./data/onu.toml",
            3,
            NaiveDate::from_ymd_opt(2026, 12, 22).unwrap(),
        )
        .expect("data/onu.toml debe cargarse sin errores");
        assert!(!dec22.items.is_empty());
        for item in &dec22.items {
            println!("[ONU 22-dic][{}] {}", item.source_name, item.title);
        }

        // 19 nov 2026 = 3.º jueves de noviembre (Día Mundial de la Filosofía)
        let phil = compute_for_date(
            &cfg,
            "⊕ ONU",
            "./data/onu.toml",
            1,
            NaiveDate::from_ymd_opt(2026, 11, 19).unwrap(),
        )
        .unwrap();
        assert!(phil.items.iter().any(|i| i.title.contains("Filosofía")));
    }
}
