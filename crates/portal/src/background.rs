use std::sync::LazyLock;

use regex::Regex;

use crate::{CatalogError, PortalClient, ORIGIN};

static IMAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<img\s+[^>]*>").unwrap());
static CLASS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\sclass\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
static SOURCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\ssrc\s*=\s*["'](/backgrounds/[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12})["']"#,
    )
    .unwrap()
});

impl PortalClient {
    pub async fn hero_background(&self) -> Result<Option<String>, CatalogError> {
        let response = self
            .http
            .get(format!("{ORIGIN}/"))
            .header(reqwest::header::ACCEPT, "text/html")
            .send()
            .await
            .map_err(|_| CatalogError::Network)?;
        if !response.status().is_success() {
            return Err(CatalogError::Status(response.status().as_u16()));
        }
        let body = Self::read_body(response).await?;
        let html = std::str::from_utf8(&body).map_err(|_| CatalogError::InvalidResponse)?;
        Ok(background_path(html).map(str::to_owned))
    }
}

fn background_path(html: &str) -> Option<&str> {
    IMAGE.find_iter(html).find_map(|tag| {
        let image = tag.as_str();
        let class = CLASS.captures(image)?;
        let names = class.get(1).or_else(|| class.get(2))?.as_str();
        if !names
            .split_ascii_whitespace()
            .any(|name| name == "hero-background")
        {
            return None;
        }
        Some(SOURCE.captures(image)?.get(1)?.as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::background_path;

    #[test]
    fn accepts_only_the_portals_background_route() {
        let path = "/backgrounds/5aeda630-0979-4f35-a4b0-dcf2ecd68cb5";
        assert_eq!(
            background_path(&format!(r#"<img src='{path}' class="hero-background">"#)),
            Some(path)
        );
        for html in [
            r#"<img class="hero-background" src="//outside.invalid/a.png">"#.to_owned(),
            format!(r#"<img class="hero-background" data-src="{path}">"#),
            format!(r#"<img class="preview" src="{path}">"#),
            format!(r#"<img class="hero-background" src="{path}?extra=1">"#),
        ] {
            assert_eq!(background_path(&html), None);
        }
    }
}
