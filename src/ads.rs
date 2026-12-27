use serde::Deserialize;
use std::{thread, time::Duration};

#[derive(Deserialize, Default)]
struct AdResponse {
    text: Option<String>,
    body: Option<String>,
    cta: Option<String>,
    brand: Option<String>,
    url: Option<String>,
    impression_url: Option<String>,
    label: Option<String>,
}

pub struct AdCard {
    pub label: String,
    pub brand: String,
    pub text: String,
    pub body: String,
    pub cta: String,
    pub url: String,
    pub impression_url: String,
}

pub fn fetch(token: String) -> Option<AdCard> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_millis(2500))
        .build();
    let response = agent
        .get("https://serve.adviverse.com/terminal")
        .query("uid", "ram-control")
        .query("client", "ram-control-windows")
        .query("tag", &token)
        .call()
        .ok()?;
    let body = response.into_string().ok()?;
    let ad: AdResponse = serde_json::from_str(&body).ok()?;
    let text = ad.text.filter(|s| !s.trim().is_empty())?;
    Some(AdCard {
        label: ad.label.unwrap_or_else(|| "ad".to_string()),
        brand: ad.brand.unwrap_or_default(),
        text,
        body: ad.body.unwrap_or_default(),
        cta: ad.cta.unwrap_or_default(),
        url: ad.url.unwrap_or_default(),
        impression_url: ad.impression_url.unwrap_or_default(),
    })
}

pub fn impression(url: &str) {
    if url.is_empty() { return; }
    let url = url.to_string();
    thread::spawn(move || {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(5))
            .build();
        let _ = agent.get(&url).call();
    });
}

pub fn click(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        let _ = open::that(url);
    }
}
