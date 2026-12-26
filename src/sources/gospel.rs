use crate::sources::{clean_text, SourceResult, TickerItem};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize, Deserialize)]
struct CachedGospel {
    date: String,
    lang: String,
    items: Vec<CachedItem>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedItem {
    badge: String,
    title: String,
    url: Option<String>,
}

/// Obtiene las lecturas y el Evangelio del día desde Evangelizo con caché local de 24 h.
pub async fn fetch(
    client: &reqwest::Client,
    config_path: &Path,
    custom_name: &str,
    readings: &[String],
    lang_override: Option<&str>,
    bar_langs: &[String],
) -> Result<SourceResult, String> {
    let today = Local::now().format("%Y%m%d").to_string();
    let raw_lang = lang_override
        .or_else(|| bar_langs.first().map(|s| s.as_str()))
        .unwrap_or("es");
    let ev_lang = map_evangelizo_lang(raw_lang);

    let cache_path = gospel_cache_path(config_path, &today, ev_lang);
    if let Ok(raw) = fs::read_to_string(&cache_path) {
        if let Ok(cached) = serde_json::from_str::<CachedGospel>(&raw) {
            if cached.date == today && cached.lang == ev_lang && !cached.items.is_empty() {
                return Ok(SourceResult {
                    items: cached
                        .items
                        .into_iter()
                        .map(|c| TickerItem {
                            title: c.title,
                            url: c.url,
                            source_name: c.badge,
                        })
                        .collect(),
                    accent_color: None,
                });
            }
        }
    }

    let mut items = Vec::new();
    let mut cached_items = Vec::new();
    let web_url = Some("https://evangelio.evangelizo.org/".to_string());

    for code in readings {
        let code_up = code.trim().to_uppercase();
        if code_up.is_empty() {
            continue;
        }
        let ref_url = format!(
            "https://feed.evangelizo.org/v2/reader.php?date={today}&type=reading_lt&lang={ev_lang}&content={code_up}"
        );
        let body_url = format!(
            "https://feed.evangelizo.org/v2/reader.php?date={today}&type=reading&lang={ev_lang}&content={code_up}"
        );

        let ref_txt = fetch_text(client, &ref_url).await.unwrap_or_default();
        let body_txt = match fetch_text(client, &body_url).await {
            Ok(t) => t,
            Err(err) => {
                eprintln!("[Ollin] Evangelizo ({code_up}): {err}");
                continue;
            }
        };

        let clean_ref = strip_html(&ref_txt);
        let clean_body = strip_html(&body_txt);
        if clean_body.is_empty() {
            continue;
        }

        let badge = reading_badge(custom_name, &code_up);
        let chunks = split_into_chunks(&clean_body, 260);
        let total = chunks.len();

        for (idx, chunk) in chunks.into_iter().enumerate() {
            let label = if idx == 0 && !clean_ref.is_empty() {
                format!("{clean_ref} — {chunk}")
            } else {
                chunk
            };
            let part_badge = if total > 1 {
                format!("{badge} ({}/{})", idx + 1, total)
            } else {
                badge.clone()
            };
            cached_items.push(CachedItem {
                badge: part_badge.clone(),
                title: label.clone(),
                url: web_url.clone(),
            });
            items.push(TickerItem {
                title: label,
                url: web_url.clone(),
                source_name: part_badge,
            });
        }
    }

    if items.is_empty() {
        return Err("No se pudieron descargar las lecturas del día desde Evangelizo".to_string());
    }

    // Guardar caché diario en disco
    if let Some(parent) = cache_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let payload = CachedGospel {
        date: today,
        lang: ev_lang.to_string(),
        items: cached_items,
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        let _ = fs::write(&cache_path, json);
    }

    Ok(SourceResult {
        items,
        accent_color: None,
    })
}

fn gospel_cache_path(config_path: &Path, yyyymmdd: &str, ev_lang: &str) -> PathBuf {
    let base = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    base.join("data")
        .join("cache")
        .join(format!("evangelio_{yyyymmdd}_{ev_lang}.json"))
}

fn map_evangelizo_lang(raw: &str) -> &'static str {
    match raw.trim().to_lowercase().as_str() {
        "la" | "lat" | "latin" => "LA",
        "en" | "eng" | "am" => "AM",
        "fr" | "fra" => "FR",
        "it" | "ita" => "IT",
        "pt" | "por" => "PT",
        "de" | "deu" => "DE",
        _ => "SP",
    }
}

fn reading_badge(custom_name: &str, code: &str) -> String {
    let base = custom_name.trim();
    if !base.is_empty() && !base.eq_ignore_ascii_case("evangelio") {
        return format!("{base} · {code}");
    }
    match code {
        "FR" => "☩ 1.ª Lectura".to_string(),
        "PS" => "♪ Salmo del día".to_string(),
        "SR" => "☩ 2.ª Lectura".to_string(),
        "GSP" => "☩ Evangelio".to_string(),
        other => format!("☩ {other}"),
    }
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Error HTTP: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    resp.text().await.map_err(|e| format!("Error leyendo texto: {e}"))
}

pub fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => {
                in_tag = false;
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }

    let decoded = out
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#039;", "'")
        .replace("&amp;", "&")
        .replace("&nbsp;", " ")
        .replace("&laquo;", "«")
        .replace("&raquo;", "»")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&hellip;", "…")
        .replace("&lsquo;", "‘")
        .replace("&rsquo;", "’")
        .replace("&ldquo;", "“")
        .replace("&rdquo;", "”");

    // Quita nota de copyright repetitiva al pie de Evangelizo si aparece
    let cleaned = clean_text(&decoded);
    if let Some(idx) = cleaned.find("Extraído de la Biblia") {
        cleaned[..idx].trim().to_string()
    } else {
        cleaned
    }
}

fn split_into_chunks(text: &str, max_chars: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();

    for word in text.split_whitespace() {
        if !current.is_empty() && current.chars().count() + 1 + word.chars().count() > max_chars {
            chunks.push(current.trim().to_string());
            current = String::new();
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.trim().is_empty() {
        chunks.push(current.trim().to_string());
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_html_cleans_evangelizo_markup() {
        let raw = "Evangelio según San Lucas <font dir=\"ltr\">1,46-56.</font><br />&quot;Mi alma canta&quot;";
        assert_eq!(
            strip_html(raw),
            "Evangelio según San Lucas 1,46-56. \"Mi alma canta\""
        );
    }
}
