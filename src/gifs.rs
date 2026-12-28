//! GIF providers: trending GIFs, search and trending search terms, with the user's own API key.
//! GIPHY: https://developers.giphy.com/docs/api/endpoint/
//! KLIPY: https://docs.klipy.com/gifs-api (trending terms via its Tenor-compatible v2 API)
use iced::widget::image::Handle;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// One GIF: a small animated preview for the grid, a bigger file to paste.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Gif {
    pub id: String,
    pub preview: String,
    pub full: String,
    pub width: u32,
    pub height: u32,
}

/// Decoded preview frames with their delays in ms.
#[derive(Clone, Debug, Default)]
pub struct Anim {
    frames: Arc<[(Handle, u32)]>,
    total: u32,
}

impl Anim {
    pub fn frame(&self, ms: u128) -> &Handle {
        let mut t = (ms % self.total.max(1) as u128) as u32;
        for (h, d) in self.frames.iter() {
            if t < *d {
                return h;
            }
            t -= d;
        }
        &self.frames[0].0
    }
}

/// API host per provider ("giphy" / "klipy"); tests may point it at a local mock server.
fn base(provider: &str) -> String {
    #[cfg(test)]
    {
        let env = if provider == "klipy" { "OC_KLIPY_BASE" } else { "OC_GIPHY_BASE" };
        if let Ok(v) = std::env::var(env) {
            return v;
        }
    }
    match provider {
        "klipy" => "https://api.klipy.com".into(),
        _ => "https://api.giphy.com".into(),
    }
}

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        let c = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .https_only(!cfg!(test))
            // Redirects are followed by `fetch_status`, which checks each target before requesting it.
            .max_redirects(0)
            .http_status_as_error(false);
        // Windows: the system TLS (SChannel) and its certificate store keep the exe small.
        // Without PlatformVerifier ureq expects its own roots and every request fails.
        #[cfg(windows)]
        let c = c.tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build());
        c.build().into()
    })
}

fn redact_secret(msg: String, secret: &str) -> String {
    let secret = secret.trim();
    if secret.is_empty() {
        return msg;
    }
    msg.replace(secret, "[redacted]")
}

fn fetch(req: ureq::RequestBuilder<ureq::typestate::WithoutBody>) -> Result<Vec<u8>, String> {
    fetch_status(req).map_err(|e| e.1)
}

/// Like `fetch`, but keeps the HTTP status (0 = no response) so 429 can trigger a failover.
fn fetch_status(req: ureq::RequestBuilder<ureq::typestate::WithoutBody>) -> Result<Vec<u8>, (u16, String)> {
    use ureq::ResponseExt;
    let mut r = req.call().map_err(|e| (0, e.to_string()))?;
    for hop in 0..=MAX_REDIRECTS {
        if !r.status().is_redirection() {
            break;
        }
        let location = r.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or("");
        let next = redirect_target(&r.get_uri().to_string(), location).ok_or((0, "invalid redirect".to_string()))?;
        // Checked before the request, so no other host is ever contacted.
        #[cfg(not(test))]
        if !is_safe_url(&next) {
            return Err((0, "redirect to a non-GIF host".into()));
        }
        if hop == MAX_REDIRECTS {
            return Err((0, "too many redirects".into()));
        }
        r = agent().get(&next).call().map_err(|e| (0, e.to_string()))?;
    }
    let status = r.status().as_u16();
    let body = r.body_mut().with_config().limit(32 << 20).read_to_vec().map_err(|e| (0, e.to_string()))?;
    if (200..300).contains(&status) {
        return Ok(body);
    }
    Err((status, api_error(status, &body)))
}

const MAX_REDIRECTS: usize = 3;

/// Absolute URL of a redirect's `Location`, resolved against the URL that answered with it.
/// Only absolute and host-relative targets: GIF CDNs use nothing else.
fn redirect_target(current: &str, location: &str) -> Option<String> {
    let location = location.trim();
    if location.starts_with("https://") || location.starts_with("http://") {
        return Some(location.into());
    }
    let (scheme, rest) = current.split_once("://")?;
    if let Some(net) = location.strip_prefix("//") {
        return Some(format!("{scheme}://{net}"));
    }
    if location.starts_with('/') {
        let authority = rest.split(['/', '?', '#']).next()?;
        return Some(format!("{scheme}://{authority}{location}"));
    }
    None
}

/// The provider's own error text (KLIPY answers a bad key with 404 + "The provided API key is invalid.").
fn api_error(status: u16, body: &[u8]) -> String {
    let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let msg = v["errors"]["message"][0].as_str().or_else(|| v["meta"]["msg"].as_str()).or_else(|| v["message"].as_str());
    let hint = match status {
        401 | 403 => crate::i18n::t("API-Key in den Einstellungen prüfen.", "Check the API key in Settings."),
        404 if msg.is_some_and(|m| m.contains("key")) => crate::i18n::t("API-Key in den Einstellungen prüfen.", "Check the API key in Settings."),
        429 => crate::i18n::t("Limit des Anbieters erreicht, später nochmal versuchen.", "Provider rate limit reached, try again later."),
        _ => "",
    };
    format!("HTTP {status}: {} {hint}", msg.unwrap_or("")).replace("  ", " ").trim().to_string()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// API keys of the providers that have one, the chosen (primary) provider first.
pub type Keys = Vec<(&'static str, String)>;

/// Trending GIFs, or search results for `query`, from the first provider with quota left.
/// Returns the provider that answered (its attribution must be shown). `lang` is a code from i18n::CODES.
pub async fn gifs(keys: Keys, query: Option<String>, lang: &'static str) -> Result<(&'static str, Vec<Gif>), String> {
    blocking(move || routed(&keys, |provider, key| gifs_from(provider, key, query.as_deref(), lang))).await
}

/// The "Trending now" search terms (the panel shows 4), routed like `gifs`.
pub async fn trending_terms(keys: Keys, lang: &'static str) -> Result<Vec<String>, String> {
    blocking(move || routed(&keys, |provider, key| terms_from(provider, key, lang)).map(|r| r.1)).await
}

fn gifs_from(provider: &str, key: &str, query: Option<&str>, lang: &str) -> Result<Vec<Gif>, (u16, String)> {
    let path = if query.is_some() { "search" } else { "trending" };
    if provider == "klipy" {
        // The key is part of the path: percent-encode anything but unreserved characters.
        let key: String = key.trim().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        let mut req = agent()
            .get(format!("{}/api/v1/{key}/gifs/{path}", base(provider)))
            .query("per_page", "36")
            .query("locale", klipy_locale(lang).1)
            .query("content_filter", "medium")
            .query("format_filter", "gif");
        if let Some(q) = query {
            req = req.query("q", q);
        }
        return parse_klipy(&fetch_status(req)?).map_err(|e| (0, e));
    }
    // GIPHY: default 25, beta keys allow up to 50; 20 keeps each call light.
    let mut req = agent().get(format!("{}/v1/gifs/{path}", base(provider))).query("api_key", key).query("limit", GIPHY_LIMIT).query("rating", "pg-13");
    if let Some(q) = query {
        req = req.query("q", q).query("lang", lang);
    }
    parse_gifs(&fetch_status(req)?).map_err(|e| (0, e))
}

const GIPHY_LIMIT: &str = "20";

/// KLIPY locales: (language_COUNTRY for trending terms, country code for GIF lists).
fn klipy_locale(lang: &str) -> (&'static str, &'static str) {
    match lang {
        "de" => ("de_DE", "de"),
        "cs" => ("cs_CZ", "cz"),
        "fr" => ("fr_FR", "fr"),
        "it" => ("it_IT", "it"),
        "ja" => ("ja_JP", "jp"),
        "tr" => ("tr_TR", "tr"),
        "es" => ("es_ES", "es"),
        _ => ("en_US", "us"),
    }
}

fn terms_from(provider: &str, key: &str, lang: &str) -> Result<Vec<String>, (u16, String)> {
    let (req, field) = if provider == "klipy" {
        let locale = klipy_locale(lang).0;
        (agent().get(format!("{}/v2/trending_terms", base(provider))).query("key", key).query("locale", locale).query("limit", "4"), "results")
    } else {
        (agent().get(format!("{}/v1/trending/searches", base(provider))).query("api_key", key), "data")
    };
    let v: serde_json::Value = serde_json::from_slice(&fetch_status(req)?).map_err(|e| (0, e.to_string()))?;
    Ok(v[field].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).take(4).collect())
}

/// Rate limit of one provider: at most `max` requests per rolling `window_min` minutes
/// (Settings → GIFs; default 100 per 60 minutes, the GIPHY and KLIPY limits).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rate {
    pub max: usize,
    pub window_min: u64,
}

impl Default for Rate {
    fn default() -> Self {
        Rate { max: 100, window_min: 60 }
    }
}

pub type Rates = std::collections::BTreeMap<String, Rate>;

static RATES: std::sync::Mutex<Rates> = std::sync::Mutex::new(Rates::new());

/// Applies the rate limits from the settings.
pub fn set_rates(r: &Rates) {
    *RATES.lock().unwrap_or_else(|e| e.into_inner()) = r.clone();
}

/// A provider's rate limit from `rates`, or the default.
pub fn rate(rates: &Rates, p: &str) -> Rate {
    rates.get(p).copied().unwrap_or_default()
}

fn name(provider: &str) -> &'static str {
    crate::secrets::GIF_PROVIDERS.iter().find(|p| p.0 == provider).map_or("?", |p| p.1)
}

/// Rolling-window request counter per provider. Timestamps are unix seconds and are saved
/// to `gif_rate_limits.json`, so a restart does not reset the quota.
#[derive(Default, Serialize, Deserialize)]
pub struct Limiter {
    calls: std::collections::HashMap<String, Vec<u64>>,
    /// After an HTTP 429: unix second until which the provider counts as exhausted.
    blocked: std::collections::HashMap<String, u64>,
    /// Provider of the last request, to log switches.
    #[serde(skip)]
    last: Option<String>,
    /// Limits per provider (from the settings, not saved here).
    #[serde(skip)]
    pub rates: Rates,
}

impl Limiter {
    /// (max requests, window in seconds) of `p`.
    fn limit(&self, p: &str) -> (usize, u64) {
        let r = rate(&self.rates, p);
        (r.max.max(1), r.window_min.max(1) * 60)
    }

    /// Requests in the window ending at `now` (the maximum while blocked by a 429).
    fn used(&mut self, p: &str, now: u64) -> usize {
        let (max, window) = self.limit(p);
        let v = self.calls.entry(p.to_string()).or_default();
        v.retain(|t| now < t.saturating_add(window));
        if self.blocked.get(p).is_some_and(|until| now < *until) { max } else { v.len() }
    }

    /// Seconds until `p` may be asked again.
    fn free_in(&self, p: &str, now: u64) -> u64 {
        let blocked = self.blocked.get(p).map_or(0, |u| u.saturating_sub(now));
        let (max, window) = self.limit(p);
        let mut v: Vec<u64> = self.calls.get(p).cloned().unwrap_or_default();
        v.sort_unstable();
        // Free once all but max-1 of the requests have left the window.
        let full = if v.len() >= max { v[v.len() - max].saturating_add(window).saturating_sub(now) } else { 0 };
        blocked.max(full)
    }

    /// The first provider in `order` with quota left, or the seconds until one is free.
    /// Records the request for the chosen provider.
    pub fn take(&mut self, order: &[&'static str], now: u64) -> Result<&'static str, u64> {
        let Some(&p) = order.iter().find(|p| self.used(p, now) < self.limit(p).0) else {
            let wait = order.iter().map(|p| self.free_in(p, now)).min().unwrap_or(0);
            let state: Vec<_> = order.iter().map(|p| format!("{}: {}/{}", name(p), self.used(p, now), self.limit(p).0)).collect();
            eprintln!("open-clipboard: GIF rate limit reached ({}), next request possible in {wait}s", state.join(", "));
            return Err(wait);
        };
        self.calls.entry(p.to_string()).or_default().push(now);
        let n = self.used(p, now);
        match self.last.replace(p.to_string()) {
            Some(prev) if prev != p => {
                let prev_used = self.used(&prev, now);
                let what = if Some(&p) == order.first() { "back to" } else { "failover to" };
                eprintln!("open-clipboard: {}: {prev_used}/{} -> {what} {} ({n}/{})", name(&prev), self.limit(&prev).0, name(p), self.limit(p).0);
            }
            _ => {}
        }
        Ok(p)
    }

    /// The provider answered 429: treat it as exhausted for a full window.
    pub fn too_many(&mut self, p: &str, now: u64) {
        let window = self.limit(p).1;
        eprintln!("open-clipboard: {} answered HTTP 429, treating it as exhausted for {window}s", name(p));
        self.blocked.insert(p.to_string(), now.saturating_add(window));
    }
}

fn limiter_path() -> PathBuf {
    crate::config::data_dir().join("gif_rate_limits.json")
}

fn with_limiter<T>(f: impl FnOnce(&mut Limiter) -> T) -> T {
    static L: std::sync::Mutex<Option<Limiter>> = std::sync::Mutex::new(None);
    let mut g = L.lock().unwrap_or_else(|e| e.into_inner());
    let l = g.get_or_insert_with(|| std::fs::read(limiter_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
    l.rates = RATES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let out = f(l);
    let _ = crate::config::write_atomic(&limiter_path(), &serde_json::to_vec(&*l).unwrap_or_default(), true);
    out
}

/// Requests per provider in the current window, for the panel's "3/100" display.
pub fn usage(order: &[&'static str]) -> Vec<(&'static str, usize)> {
    with_limiter(|l| order.iter().map(|p| (*p, l.used(p, now_secs()))).collect())
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Calls the first provider with quota; on HTTP 429 marks it exhausted and tries the next.
fn routed<T>(keys: &Keys, mut call: impl FnMut(&'static str, &str) -> Result<T, (u16, String)>) -> Result<(&'static str, T), String> {
    let order: Vec<&'static str> = keys.iter().map(|k| k.0).collect();
    loop {
        let p = with_limiter(|l| l.take(&order, now_secs())).map_err(|wait| {
            format!(
                "{} {}",
                crate::i18n::t("Abfrage-Limit aller GIF-Anbieter erreicht.", "Request limit of all GIF providers reached."),
                crate::i18n::t("Nächste Anfrage in", "Next request in").to_string() + &format!(" {} min.", wait.div_ceil(60).max(1))
            )
        })?;
        let key = &keys.iter().find(|k| k.0 == p).expect("order comes from keys").1;
        match call(p, key) {
            Ok(v) => return Ok((p, v)),
            Err((429, _)) => with_limiter(|l| l.too_many(p, now_secs())),
            Err((_, e)) => return Err(redact_secret(e, key)),
        }
    }
}

/// Restricts GIF preview/download URLs to HTTPS on GIPHY and KLIPY hosts (guards against SSRF).
fn is_safe_url(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("https://") else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return false;
    }
    let host = authority.to_ascii_lowercase();
    matches!(host.as_str(), "giphy.com" | "klipy.com" | "klipy.co")
        || host.ends_with(".giphy.com")
        || host.ends_with(".klipy.com")
        || host.ends_with(".klipy.co")
}

fn http_url(x: &serde_json::Value) -> Option<String> {
    x["url"].as_str().filter(|u| is_safe_url(u)).map(str::to_owned)
}

/// KLIPY: data.data[] with file.{hd,md,sm,xs}.gif; ads (type "ad") have no file and are skipped.
fn parse_klipy(body: &[u8]) -> Result<Vec<Gif>, String> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    Ok(v["data"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| {
            let f = &g["file"];
            let p = &f["sm"]["gif"];
            let id = g["id"].as_u64().map(|n| n.to_string()).or_else(|| g["id"].as_str().map(|s| s.chars().filter(char::is_ascii_alphanumeric).collect()))?;
            Some(Gif {
                id: format!("k{id}"),
                preview: http_url(p)?,
                full: http_url(&f["md"]["gif"]).or_else(|| http_url(&f["hd"]["gif"])).or_else(|| http_url(p))?,
                width: p["width"].as_u64().filter(|n| *n > 0)? as u32,
                height: p["height"].as_u64().filter(|n| *n > 0)? as u32,
            })
        })
        .collect())
}

fn parse_gifs(body: &[u8]) -> Result<Vec<Gif>, String> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    // GIPHY sends sizes as strings ("100").
    let num = |x: &serde_json::Value| x.as_str().and_then(|s| s.parse().ok()).or_else(|| x.as_u64().map(|n| n as u32)).filter(|n| *n > 0);
    let url = http_url;
    Ok(v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| {
            let im = &g["images"];
            let p = if im["fixed_width_small"].is_object() { &im["fixed_width_small"] } else { &im["fixed_width"] };
            Some(Gif {
                id: g["id"].as_str()?.chars().filter(char::is_ascii_alphanumeric).collect(),
                preview: url(p)?,
                full: url(&im["downsized"]).or_else(|| url(&im["original"]))?,
                width: num(&p["width"])?,
                height: num(&p["height"])?,
            })
        })
        .filter(|g| !g.id.is_empty())
        .collect())
}

/// Downloads and decodes a preview.
pub async fn anim(url: String) -> Result<Anim, String> {
    if !is_safe_url(&url) {
        return Err("invalid GIF URL".into());
    }
    blocking(move || decode(&fetch(agent().get(&url))?)).await
}

const MAX_DECODED: usize = 64 << 20;

fn decode(bytes: &[u8]) -> Result<Anim, String> {
    decode_max(bytes, MAX_DECODED)
}

fn decode_max(bytes: &[u8], max_decoded: usize) -> Result<Anim, String> {
    use image::{AnimationDecoder, ImageDecoder, Limits};
    let mut dec = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(64 << 20);
    dec.set_limits(limits).map_err(|e| e.to_string())?;
    let mut frames = Vec::new();
    let mut bytes_total = 0usize;
    // shortcut: caps long previews at 80 frames / 64 MiB decoded to bound memory; previews are short anyway.
    for f in dec.into_frames().take(80) {
        let f = f.map_err(|e| e.to_string())?;
        bytes_total += f.buffer().len();
        if bytes_total > max_decoded && !frames.is_empty() {
            break;
        }
        let (n, d) = f.delay().numer_denom_ms();
        let ms = n / d.max(1);
        // Like browsers: tiny delays mean 100 ms.
        let ms = if ms < 20 { 100 } else { ms };
        let buf = f.into_buffer();
        frames.push((Handle::from_rgba(buf.width(), buf.height(), buf.into_raw()), ms));
    }
    if frames.is_empty() {
        return Err("empty GIF".into());
    }
    let total = frames.iter().map(|f| f.1).sum();
    Ok(Anim { frames: frames.into(), total })
}

/// Downloads the GIF to paste into the cache folder.
pub async fn download(gif: Gif) -> Result<(PathBuf, Arc<[u8]>), String> {
    if !is_safe_url(&gif.full) {
        return Err("invalid GIF URL".into());
    }
    // Re-validate id (may come from recent_gifs.json on disk) so it can never escape the cache dir.
    let safe_id: String = gif.id.chars().filter(char::is_ascii_alphanumeric).take(64).collect();
    if safe_id.is_empty() {
        return Err("invalid GIF id".into());
    }
    blocking(move || {
        let bytes: Arc<[u8]> = fetch(agent().get(&gif.full))?.into();
        if !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
            return Err("invalid GIF data".into());
        }
        let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("open-clipboard").join("gifs");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("{safe_id}.gif"));
        crate::config::write_atomic(&path, &bytes, false).map_err(|e| e.to_string())?;
        prune_cache(&dir, 40);
        Ok((path, bytes))
    })
    .await
}

/// Keeps only the `max` newest cached GIFs so the cache directory cannot grow unboundedly.
fn prune_cache(dir: &std::path::Path, max: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (m.modified().ok(), e.path()))
        })
        .collect();
    if files.len() <= max {
        return;
    }
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, p) in files.into_iter().skip(max) {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn redirect_targets_resolve_and_are_checked() {
        use super::{is_safe_url, redirect_target};
        let cur = "https://media.giphy.com/media/a/giphy.gif?cid=1";
        assert_eq!(redirect_target(cur, "/media/b.gif").as_deref(), Some("https://media.giphy.com/media/b.gif"));
        assert_eq!(redirect_target(cur, "//i.giphy.com/c.gif").as_deref(), Some("https://i.giphy.com/c.gif"));
        assert_eq!(redirect_target(cur, "https://evil.example/x.gif").as_deref(), Some("https://evil.example/x.gif"));
        assert!(!is_safe_url(&redirect_target(cur, "https://evil.example/x.gif").unwrap()));
        assert!(!is_safe_url(&redirect_target(cur, "//evil.example/x.gif").unwrap()));
        assert_eq!(redirect_target(cur, "x.gif"), None);
        assert_eq!(redirect_target(cur, ""), None);
    }

    #[test]
    fn parses_giphy_response() {
        let body = br#"{"data":[
            {"id":"abc12","images":{"fixed_width_small":{"url":"https://media.giphy.com/a/100.gif","width":"100","height":"56"},
             "downsized":{"url":"https://media.giphy.com/a/giphy-downsized.gif"},"original":{"url":"https://media.giphy.com/a/giphy.gif"}}},
            {"id":"../evil","images":{"fixed_width":{"url":"https://media2.giphy.com/y.gif","width":"200","height":"100"},"original":{"url":"https://media2.giphy.com/o.gif"}}},
            {"id":"bad","images":{"fixed_width_small":{"url":"file:///etc/passwd","width":"1","height":"1"}}},
            {"id":"ssrf","images":{"fixed_width_small":{"url":"https://127.0.0.1/a.gif","width":"1","height":"1"},"original":{"url":"https://giphy.com@evil.test/b.gif"}}},
            {"id":"plainhttp","images":{"fixed_width_small":{"url":"http://media.giphy.com/a.gif","width":"1","height":"1"},"original":{"url":"http://media.giphy.com/b.gif"}}}
        ],"meta":{"status":200}}"#;
        let g = super::parse_gifs(body).unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].id.as_str(), g[0].width, g[0].height), ("abc12", 100, 56));
        assert!(g[0].full.ends_with("downsized.gif"));
        assert_eq!(g[1].id, "evil");
        assert!(g[1].full.ends_with("o.gif"));
        assert!(!super::is_safe_url("https://evil.example/giphy.com/a.gif"));
        assert!(!super::is_safe_url("https://media.giphy.com:8443/a.gif"));
        assert_eq!(super::redact_secret("failed https://api.klipy.com/api/v1/SECRET123/gifs".into(), "SECRET123"), "failed https://api.klipy.com/api/v1/[redacted]/gifs");
    }

    use super::{Limiter, Rate};
    const MAX_PER_WINDOW: usize = 100;
    const WINDOW_SECS: u64 = 3600;
    const BOTH: [&str; 2] = ["giphy", "klipy"];

    #[test]
    fn rate_limit_normal_operation_uses_primary() {
        let mut l = Limiter::default();
        for i in 0..MAX_PER_WINDOW as u64 {
            assert_eq!(l.take(&BOTH, 1000 + i), Ok("giphy"));
        }
    }

    #[test]
    fn rate_limit_fails_over_on_request_101() {
        let mut l = Limiter::default();
        for _ in 0..MAX_PER_WINDOW {
            assert_eq!(l.take(&BOTH, 1000), Ok("giphy"));
        }
        assert_eq!(l.take(&BOTH, 1001), Ok("klipy"));
        assert_eq!(l.used("klipy", 1001), 1);
    }

    #[test]
    fn rate_limit_returns_to_primary_after_window() {
        let mut l = Limiter::default();
        for _ in 0..MAX_PER_WINDOW {
            l.take(&BOTH, 1000).unwrap();
        }
        assert_eq!(l.take(&BOTH, 1000 + WINDOW_SECS - 1), Ok("klipy"));
        assert_eq!(l.take(&BOTH, 1000 + WINDOW_SECS), Ok("giphy"));
    }

    #[test]
    fn rate_limit_429_fails_over_for_the_window() {
        let mut l = Limiter::default();
        assert_eq!(l.take(&BOTH, 1000), Ok("giphy"));
        l.too_many("giphy", 1000);
        assert_eq!(l.take(&BOTH, 1001), Ok("klipy"));
        assert_eq!(l.take(&BOTH, 1000 + WINDOW_SECS - 1), Ok("klipy"));
        assert_eq!(l.take(&BOTH, 1000 + WINDOW_SECS), Ok("giphy"));
    }

    #[test]
    fn rate_limit_both_exhausted_reports_wait() {
        let mut l = Limiter::default();
        for _ in 0..MAX_PER_WINDOW {
            l.take(&BOTH, 1000).unwrap();
        }
        for _ in 0..MAX_PER_WINDOW {
            assert_eq!(l.take(&BOTH, 1600), Ok("klipy"));
        }
        // GIPHY's oldest request leaves the window first: 1000 + 3600 - 2000.
        assert_eq!(l.take(&BOTH, 2000), Err(2600));
        // Only one provider configured: no failover target.
        assert_eq!(Limiter::default().take(&["klipy"], 0).map(|_| ()), Ok(()));
    }

    #[test]
    fn rate_limit_per_provider_settings() {
        let mut l = Limiter::default();
        l.rates.insert("giphy".into(), Rate { max: 2, window_min: 10 });
        l.rates.insert("klipy".into(), Rate { max: 1, window_min: 1 });
        assert_eq!(l.take(&BOTH, 0), Ok("giphy"));
        assert_eq!(l.take(&BOTH, 0), Ok("giphy"));
        assert_eq!(l.take(&BOTH, 1), Ok("klipy"));
        // Both full: KLIPY frees up first, after its 1-minute window.
        assert_eq!(l.take(&BOTH, 2), Err(59));
        assert_eq!(l.take(&BOTH, 61), Ok("klipy"));
        assert_eq!(l.take(&BOTH, 600), Ok("giphy"));
        // 429 blocks for the provider's own window.
        l.too_many("klipy", 1000);
        assert_eq!(l.free_in("klipy", 1000), 60);
    }

    #[test]
    fn rate_limit_survives_restart() {
        let mut l = Limiter::default();
        for _ in 0..MAX_PER_WINDOW {
            l.take(&BOTH, 1000).unwrap();
        }
        let mut l: Limiter = serde_json::from_slice(&serde_json::to_vec(&l).unwrap()).unwrap();
        assert_eq!(l.take(&BOTH, 1001), Ok("klipy"));
    }

    #[test]
    fn shows_provider_error_text() {
        let e = super::api_error(404, br#"{"result":false,"errors":{"message":["The provided API key is invalid."]}}"#);
        assert!(e.starts_with("HTTP 404: The provided API key is invalid."), "{e}");
        assert_eq!(super::api_error(500, b"oops"), "HTTP 500:");
    }

    #[test]
    fn parses_klipy_response() {
        let body = br#"{"result":true,"data":{"data":[
            {"id":8041071659142944,"type":"gif","file":{
              "md":{"gif":{"url":"https://static.klipy.com/a/md.gif","width":498,"height":498}},
              "sm":{"gif":{"url":"https://static.klipy.com/a/sm.gif","width":220,"height":110}}}},
            {"id":1,"type":"ad","content":"<html></html>"}
        ],"current_page":1,"has_next":true}}"#;
        let g = super::parse_klipy(body).unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!((g[0].id.as_str(), g[0].width, g[0].height), ("k8041071659142944", 220, 110));
        assert!(g[0].full.ends_with("md.gif") && g[0].preview.ends_with("sm.gif"));
    }

    #[test]
    fn decodes_and_cycles_frames() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame, RgbaImage};
        let mut bytes = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut bytes);
            for c in [0u8, 255] {
                let f = Frame::from_parts(RgbaImage::from_pixel(4, 3, image::Rgba([c, 0, 0, 255])), 0, 0, Delay::from_numer_denom_ms(200, 1));
                enc.encode_frame(f).unwrap();
            }
        }
        let a = super::decode(&bytes).unwrap();
        assert_eq!((a.frames.len(), a.total), (2, 400));
        assert_eq!(a.frame(250), &a.frames[1].0);
        assert_eq!(a.frame(450), &a.frames[0].0);
        // Decoded-size budget: each 4x3 frame is 48 bytes, so 60 bytes keeps only the first.
        assert_eq!(super::decode_max(&bytes, 60).unwrap().frames.len(), 1);
    }
}
