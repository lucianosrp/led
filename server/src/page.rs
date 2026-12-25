//! The web page, built into the program: one HTML file with its style and
//! script inside, so opening a link is a single small download.

use std::io::Write;

use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};

pub struct Page {
    pub html: Vec<u8>,
    pub html_gz: Vec<u8>,
    pub sw: Vec<u8>,
    pub etag: String,
    /// allows this page's own style and script, and nothing else
    pub csp: String,
}

pub const ICONS: [(&str, &[u8]); 4] = [
    ("/icon-180.png", include_bytes!("../web/icon-180.png")),
    ("/icon-192.png", include_bytes!("../web/icon-192.png")),
    ("/icon-512.png", include_bytes!("../web/icon-512.png")),
    ("/icon-mask.png", include_bytes!("../web/icon-mask.png")),
];

/// Without indentation, blank lines and whole-line comments.
fn squeeze(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for l in s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")) {
        if l.starts_with("/*") && l.ends_with("*/") {
            continue;
        }
        out.push_str(l);
        out.push('\n');
    }
    out
}

pub fn gzip(b: &[u8]) -> Vec<u8> {
    let mut z = GzEncoder::new(Vec::new(), Compression::best());
    let _ = z.write_all(b);
    z.finish().unwrap_or_default()
}

pub fn base64(b: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

impl Page {
    pub fn new() -> Self {
        let css = squeeze(include_str!("../web/app.css"));
        let js = squeeze(&[include_str!("../web/money.js"), include_str!("../web/app.js")].join("\n"));
        let html = squeeze(include_str!("../web/index.html")).replace("/*css*/", &css).replace("/*js*/", &js);
        let hash = |s: &str| format!("'sha256-{}'", base64(&Sha256::digest(s.as_bytes())));
        let csp = format!(
            "default-src 'none'; script-src {}; style-src {}; img-src 'self' data:; connect-src 'self'; manifest-src 'self'; \
             worker-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
            hash(&js),
            hash(&css)
        );
        let etag: String = Sha256::digest(html.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
        let sw = include_str!("../web/sw.js").replace("VERSION", &etag).into_bytes();
        Self { html_gz: gzip(html.as_bytes()), html: html.into_bytes(), sw, etag, csp }
    }
}

/// What makes the page installable. The installed app keeps its own storage on
/// an iPhone, so it starts at the personal link and knows who it is.
pub fn manifest(key: Option<&str>) -> String {
    let start = key.map_or("/".to_string(), |k| format!("/u/{k}"));
    serde_json::json!({
        "id": "/", "name": "led", "short_name": "led", "description": "Shared expenses",
        "start_url": start, "scope": "/", "display": "standalone",
        "background_color": "#f3f4f6", "theme_color": "#0f6b50",
        "icons": [
            {"src": "/icon-192.png", "sizes": "192x192", "type": "image/png"},
            {"src": "/icon-512.png", "sizes": "512x512", "type": "image/png"},
            {"src": "/icon-mask.png", "sizes": "512x512", "type": "image/png", "purpose": "maskable"}
        ]
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_small_page_with_everything_in_it() {
        assert_eq!((base64(b"a"), base64(b"ab"), base64(b"abc")), ("YQ==".into(), "YWI=".into(), "YWJj".into()));
        let p = Page::new();
        let html = String::from_utf8(p.html.clone()).unwrap();
        assert!(!html.contains("/*css*/") && !html.contains("/*js*/"));
        assert_eq!(html.matches("</script>").count(), 1, "nothing in the script ends it early");
        assert!(p.html_gz.len() < 50_000, "{} bytes", p.html_gz.len());
        assert!(manifest(Some("abc")).contains("\"/u/abc\""));
    }
}
