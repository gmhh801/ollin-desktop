pub mod astronomy;
pub mod calendars;
pub mod gospel;
pub mod liturgy;
pub mod observances;
pub mod rss;
pub mod text_file;

use crate::config::{LocationConfig, SourceConfig};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct TickerItem {
    pub title: String,
    pub url: Option<String>,
    pub source_name: String,
}

#[derive(Debug, Clone)]
pub struct SourceResult {
    pub items: Vec<TickerItem>,
    pub accent_color: Option<String>,
}

pub async fn fetch_source(
    source: &SourceConfig,
    config_path: &Path,
    location: Option<&LocationConfig>,
    bar_langs: &[String],
    client: &reqwest::Client,
) -> Result<SourceResult, String> {
    match source {
        SourceConfig::Rss {
            name,
            url,
            max_items,
            ..
        } => rss::fetch(client, name, url, *max_items).await.map(|items| {
            SourceResult {
                items,
                accent_color: None,
            }
        }),
        SourceConfig::TextFile {
            name,
            path,
            max_items,
        } => text_file::read(config_path, name, path, *max_items)
            .await
            .map(|items| SourceResult {
                items,
                accent_color: None,
            }),
        SourceConfig::Astronomy { name, items, .. } => Ok(SourceResult {
            items: astronomy::compute(name, items, location),
            accent_color: None,
        }),
        SourceConfig::Liturgy {
            name,
            mode,
            sanctoral_path,
            langs,
            ..
        } => {
            let effective_langs = langs.as_deref().unwrap_or(bar_langs);
            Ok(liturgy::compute(
                config_path,
                name,
                mode,
                sanctoral_path.as_deref(),
                effective_langs,
            ))
        }
        SourceConfig::Calendar {
            name,
            tradition,
            langs,
            ..
        } => {
            let effective_langs = langs.as_deref().unwrap_or(bar_langs);
            Ok(calendars::compute(name, tradition, location, effective_langs))
        }
        SourceConfig::Observances {
            name,
            path,
            upcoming,
            ..
        } => observances::compute(config_path, name, path, *upcoming),
        SourceConfig::DailyGospel {
            name,
            readings,
            lang,
            ..
        } => gospel::fetch(client, config_path, name, readings, lang.as_deref(), bar_langs).await,
    }
}

pub fn clean_text(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn sanitize_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        Some(trimmed.to_string())
    } else {
        None
    }
}
