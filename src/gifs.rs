//! GIF providers: trending GIFs, search and trending search terms, with the user's own API key.
//! GIPHY: https://developers.giphy.com/docs/api/endpoint/
//! KLIPY: https://docs.klipy.com/gifs-api (trending terms via its Tenor-compatible v2 API)
use iced::widget::image::Handle;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// One GIF: a small animated preview for the grid, a bigger file to paste.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gif {
    pub id: String,
    pub preview: String,
    pub full: String,
    pub width: u32,
    pub height: u32,
}

/// Decoded preview frames with their delays in ms.
#[derive(Clone, Debug)]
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

/// API host per provider ("giphy" / "klipy"); tests point it at a local mock server.
fn base(provider: &str) -> String {
    match provider {
        "klipy" => std::env::var("OC_KLIPY_BASE").unwrap_or_else(|_| "https://api.klipy.com".into()),
        _ => std::env::var("OC_GIPHY_BASE").unwrap_or_else(|_| "https://api.giphy.com".into()),
    }
}

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        let c = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).http_status_as_error(false);
        // Windows: the system TLS (SChannel) and its certificate store keep the exe small.
        // Without PlatformVerifier ureq expects its own roots and every request fails.
        #[cfg(windows)]
        let c = c.tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build());
        c.build().into()
    })
}

fn fetch(req: ureq::RequestBuilder<ureq::typestate::WithoutBody>) -> Result<Vec<u8>, String> {
    let mut r = req.call().map_err(|e| e.to_string())?;
    let status = r.status().as_u16();
    let body = r.body_mut().with_config().limit(32 << 20).read_to_vec().map_err(|e| e.to_string())?;
    if (200..300).contains(&status) {
        return Ok(body);
    }
    Err(api_error(status, &body))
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

/// Trending GIFs, or search results for `query`. `lang` is "de" or "en".
pub async fn gifs(provider: &'static str, key: String, query: Option<String>, lang: &'static str) -> Result<Vec<Gif>, String> {
    blocking(move || {
        let path = if query.is_some() { "search" } else { "trending" };
        if provider == "klipy" {
            // The key is part of the path: percent-encode anything but unreserved characters.
            let key: String = key.trim().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
            let mut req = agent()
                .get(format!("{}/api/v1/{key}/gifs/{path}", base(provider)))
                .query("per_page", "36")
                .query("locale", if lang == "de" { "de" } else { "us" })
                .query("content_filter", "medium")
                .query("format_filter", "gif");
            if let Some(q) = &query {
                req = req.query("q", q);
            }
            return parse_klipy(&fetch(req)?);
        }
        let mut req = agent().get(format!("{}/v1/gifs/{path}", base(provider))).query("api_key", &key).query("limit", "36").query("rating", "pg-13");
        if let Some(q) = &query {
            req = req.query("q", q).query("lang", lang);
        }
        parse_gifs(&fetch(req)?)
    })
    .await
}

/// The "Trending now" search terms (the panel shows 4).
pub async fn trending_terms(provider: &'static str, key: String, lang: &'static str) -> Result<Vec<String>, String> {
    blocking(move || {
        let (req, field) = if provider == "klipy" {
            let locale = if lang == "de" { "de_DE" } else { "en_US" };
            (agent().get(format!("{}/v2/trending_terms", base(provider))).query("key", &key).query("locale", locale).query("limit", "4"), "results")
        } else {
            (agent().get(format!("{}/v1/trending/searches", base(provider))).query("api_key", &key), "data")
        };
        let v: serde_json::Value = serde_json::from_slice(&fetch(req)?).map_err(|e| e.to_string())?;
        Ok(v[field].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).take(4).collect())
    })
    .await
}

fn http_url(x: &serde_json::Value) -> Option<String> {
    x["url"].as_str().filter(|u| u.starts_with("https://") || u.starts_with("http://")).map(str::to_owned)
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
    blocking(move || decode(&fetch(agent().get(&url))?)).await
}

fn decode(bytes: &[u8]) -> Result<Anim, String> {
    use image::AnimationDecoder;
    let dec = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut frames = Vec::new();
    // shortcut: caps long previews at 80 frames to bound memory; previews are short anyway.
    for f in dec.into_frames().take(80) {
        let f = f.map_err(|e| e.to_string())?;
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
    blocking(move || {
        let bytes: Arc<[u8]> = fetch(agent().get(&gif.full))?.into();
        let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("open-clipboard").join("gifs");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        // The id is sanitised to [A-Za-z0-9] in parse_gifs, so it can't leave the folder.
        let path = dir.join(format!("{}.gif", gif.id));
        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
        Ok((path, bytes))
    })
    .await
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_giphy_response() {
        let body = br#"{"data":[
            {"id":"abc12","images":{"fixed_width_small":{"url":"https://media.giphy.com/a/100.gif","width":"100","height":"56"},
             "downsized":{"url":"https://media.giphy.com/a/giphy-downsized.gif"},"original":{"url":"https://media.giphy.com/a/giphy.gif"}}},
            {"id":"../evil","images":{"fixed_width":{"url":"https://x/y.gif","width":"200","height":"100"},"original":{"url":"https://x/o.gif"}}},
            {"id":"bad","images":{"fixed_width_small":{"url":"file:///etc/passwd","width":"1","height":"1"}}}
        ],"meta":{"status":200}}"#;
        let g = super::parse_gifs(body).unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].id.as_str(), g[0].width, g[0].height), ("abc12", 100, 56));
        assert!(g[0].full.ends_with("downsized.gif"));
        assert_eq!(g[1].id, "evil");
        assert!(g[1].full.ends_with("o.gif"));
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
    }
}
