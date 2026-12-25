//! The web page, built into the program: one HTML file with its style and
//! script inside, so opening a link is a single small download.
//!
//! The script is written as modules, so each file says what it needs and can be
//! tested alone. Here they become one: joined in this order, without their
//! imports and exports.

use std::io::Write;

use flate2::{Compression, write::GzEncoder};
use led_core::random::{base64, hex};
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
    ("/icon-180.png", include_bytes!("../../app/icon-180.png")),
    ("/icon-192.png", include_bytes!("../../app/icon-192.png")),
    ("/icon-512.png", include_bytes!("../../app/icon-512.png")),
    ("/icon-mask.png", include_bytes!("../../app/icon-mask.png")),
];

macro_rules! scripts {
    ($($name:literal)*) => { [$(include_str!(concat!("../../app/js/", $name, ".js"))),*] };
}
/// What runs at once in one file uses only the files before it.
const SCRIPTS: [&str; 14] =
    scripts!("money" "days" "state" "columns" "look" "find" "sync" "sheet" "entry" "group" "me" "spending" "pages" "start");

/// The modules as one script.
fn join(files: &[&str]) -> String {
    let mut out = String::new();
    let mut importing = false;
    for l in files.iter().flat_map(|f| f.lines()) {
        importing |= l.starts_with("import ");
        if !importing {
            out.push_str(l.strip_prefix("export ").unwrap_or(l));
            out.push('\n');
        }
        importing &= !l.ends_with(';');
    }
    out
}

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

impl Page {
    pub fn new() -> Self {
        let css = squeeze(include_str!("../../app/app.css"));
        let js = squeeze(&join(&SCRIPTS));
        let html = squeeze(include_str!("../../app/index.html")).replace("/*css*/", &css).replace("/*js*/", &js);
        let hash = |s: &str| format!("'sha256-{}'", base64(&Sha256::digest(s.as_bytes())));
        let csp = format!(
            "default-src 'none'; script-src {}; style-src {}; img-src 'self' data:; connect-src 'self'; manifest-src 'self'; \
             worker-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
            hash(&js),
            hash(&css)
        );
        let etag = hex(&Sha256::digest(html.as_bytes())[..8]);
        let sw = include_str!("../../app/sw.js").replace("VERSION", &etag).into_bytes();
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
    fn modules_become_one_script() {
        let all = join(&[
            "import { a } from \"./a.js\";\nimport {\n  b,\n} from \"./b.js\";\nexport const c = 1;\n",
            "export function d() {}\nd();\n",
        ]);
        assert_eq!(all, "const c = 1;\nfunction d() {}\nd();\n");
        let js = join(&SCRIPTS);
        assert!(!js.contains("\nimport ") && !js.contains("\nexport "));
        // in one script nothing may be named twice
        let named = |l: &str| {
            let l = l.strip_prefix("async ").unwrap_or(l);
            let rest = ["const ", "let ", "function "].iter().find_map(|k| l.strip_prefix(k))?;
            Some(rest.split(|c: char| !c.is_alphanumeric() && !"_$".contains(c)).next()?.to_string())
        };
        let mut names: Vec<String> = js.lines().filter_map(named).filter(|n| !n.is_empty()).collect();
        assert!(names.len() > 100, "{}", names.len());
        names.sort();
        let twice: Vec<&String> = names.windows(2).filter(|w| w[0] == w[1]).map(|w| &w[0]).collect();
        assert!(twice.is_empty(), "{twice:?}");
    }

    #[test]
    fn one_small_page_with_everything_in_it() {
        let p = Page::new();
        let html = String::from_utf8(p.html.clone()).unwrap();
        assert!(!html.contains("/*css*/") && !html.contains("/*js*/"));
        assert_eq!(html.matches("</script>").count(), 1, "nothing in the script ends it early");
        assert!(p.html_gz.len() < 50_000, "{} bytes", p.html_gz.len());
        assert!(manifest(Some("abc")).contains("\"/u/abc\""));
    }
}
