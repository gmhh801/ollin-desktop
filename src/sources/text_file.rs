use crate::config::resolve_relative_path;
use crate::sources::{clean_text, sanitize_url, TickerItem};
use std::path::Path;

pub async fn read(
    config_path: &Path,
    custom_name: &str,
    raw_path: &str,
    max_items: usize,
) -> Result<Vec<TickerItem>, String> {
    let resolved = resolve_relative_path(config_path, raw_path);
    let content = tokio::fs::read_to_string(&resolved)
        .await
        .map_err(|e| format!("Error leyendo archivo {}: {e}", resolved.display()))?;

    let source_name = if !custom_name.trim().is_empty() {
        custom_name.trim().to_string()
    } else {
        resolved
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Texto")
            .to_string()
    };

    let mut items = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let (title_part, url_part) = match line.split_once('|') {
            Some((left, right)) => (clean_text(left), sanitize_url(right)),
            None => (clean_text(line), None),
        };

        if title_part.is_empty() {
            continue;
        }

        items.push(TickerItem {
            title: title_part,
            url: url_part,
            source_name: source_name.clone(),
        });

        if items.len() >= max_items {
            break;
        }
    }

    Ok(items)
}
