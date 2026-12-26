use crate::sources::{clean_text, sanitize_url, TickerItem};

pub async fn fetch(
    client: &reqwest::Client,
    custom_name: &str,
    url: &str,
    max_items: usize,
) -> Result<Vec<TickerItem>, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Error descargando RSS {url}: {e}"))?;

    if !response.status().is_success() {
        return Err(format!("RSS {url} respondió HTTP {}", response.status()));
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("Error leyendo cuerpo de {url}: {e}"))?;

    let feed = feed_rs::parser::parse(&bytes[..])
        .map_err(|e| format!("Error parseando feed {url}: {e}"))?;

    let source_name = if !custom_name.trim().is_empty() {
        custom_name.trim().to_string()
    } else {
        feed.title
            .map(|t| clean_text(&t.content))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "RSS".to_string())
    };

    let mut items = Vec::new();
    for entry in feed.entries.into_iter().take(max_items) {
        let title = entry
            .title
            .map(|t| clean_text(&t.content))
            .unwrap_or_default();

        if title.is_empty() {
            continue;
        }

        let link = entry.links.into_iter().find_map(|l| sanitize_url(&l.href));

        items.push(TickerItem {
            title,
            url: link,
            source_name: source_name.clone(),
        });
    }

    Ok(items)
}
