//! The HTTP side: a few worker threads on tiny_http, meant to sit behind a
//! proxy that speaks HTTPS.
//!
//! GET  /, /g/{link}, /u/{key}      the page (it reads the address itself)
//! GET  /sw.js, /icon-*.png, /app.webmanifest, /u/{key}/app.webmanifest, /healthz
//! GET  /api/peek/{link}            a group's name and people, before joining
//! POST /api/join                   take a seat: {link, member | name}
//! POST /api/sync                   {since: {group: rev}, ops: [...]} -> what changed
//! GET  /api/rates                  the latest rates, for previews
//!
//! Who is asking: `Authorization: Bearer {key}`, or the cookie set with it.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Deserialize;
use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::page::{self, Page};
use crate::store::{Me, Op, Store};

const WORKERS: usize = 8;
const MAX_BODY: u64 = 1024 * 1024;
const MAX_OPS: usize = 500;
const JSON: &str = "application/json";

pub struct App {
    pub store: Store,
    pub page: Page,
    /// behind a proxy that says who the visitor is (CF-Connecting-IP)
    pub proxy: bool,
    pub visits: Mutex<HashMap<String, (f64, Instant)>>,
}

pub struct Reply {
    pub status: u16,
    pub kind: &'static str,
    pub body: Vec<u8>,
    pub headers: Vec<(&'static str, String)>,
}

impl Reply {
    fn new(status: u16, kind: &'static str, body: impl Into<Vec<u8>>) -> Self {
        Self { status, kind, body: body.into(), headers: vec![] }
    }
    fn json(v: &Value) -> Self {
        Self::new(200, JSON, v.to_string())
    }
    fn error(status: u16, why: &str) -> Self {
        Self::new(status, JSON, json!({"error": why}).to_string())
    }
    fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }
}

/// The parts of a request the app looks at.
#[derive(Default)]
pub struct Ask {
    pub post: bool,
    pub path: String,
    pub key: Option<String>,
    pub origin: Option<String>,
    pub host: Option<String>,
    pub json: bool,
    pub gzip: bool,
    pub etag: Option<String>,
    pub visitor: String,
    pub body: Vec<u8>,
}

/// A key or link as we make them; anything else is not looked up.
fn is_token(s: &str) -> bool {
    s.len() == 22 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn cookie(key: &str) -> String {
    format!("led={key}; Path=/; Max-Age=34560000; HttpOnly; Secure; SameSite=Lax")
}

#[derive(Deserialize)]
struct Join {
    link: String,
    member: Option<String>,
    name: Option<String>,
}

#[derive(Deserialize, Default)]
struct Sync {
    #[serde(default)]
    since: BTreeMap<String, i64>,
    #[serde(default)]
    ops: Vec<Value>,
}

impl App {
    /// False when this visitor asks too much: 200 at once, then 10 a second.
    fn allow(&self, visitor: &str, cost: f64) -> bool {
        let mut v = self.visits.lock().unwrap_or_else(|e| e.into_inner());
        if v.len() > 20_000 {
            v.clear();
        }
        let now = Instant::now();
        let (left, at) = v.entry(visitor.to_string()).or_insert((200.0, now));
        *left = (*left + now.duration_since(*at).as_secs_f64() * 10.0).min(200.0);
        *at = now;
        if *left < cost {
            return false;
        }
        *left -= cost;
        true
    }

    pub fn answer(&self, a: &Ask) -> Reply {
        let path = a.path.split('?').next().unwrap_or("/");
        if path == "/healthz" {
            return Reply::new(200, "text/plain", "ok");
        }
        if !a.post {
            if let Some((_, png)) = page::ICONS.iter().find(|(p, _)| *p == path) {
                return Reply::new(200, "image/png", *png).with("Cache-Control", "public, max-age=604800");
            }
            match path {
                "/sw.js" => return Reply::new(200, "text/javascript", self.page.sw.clone()).with("Cache-Control", "no-cache"),
                "/robots.txt" => return Reply::new(200, "text/plain", "User-agent: *\nDisallow: /\n"),
                "/app.webmanifest" => return Reply::new(200, "application/manifest+json", page::manifest(None)),
                _ => {}
            }
            if let Some(key) = path.strip_prefix("/u/").and_then(|p| p.strip_suffix("/app.webmanifest")).filter(|k| is_token(k)) {
                return Reply::new(200, "application/manifest+json", page::manifest(Some(key))).with("Cache-Control", "no-store");
            }
            if path == "/" || path.starts_with("/g/") || path.starts_with("/u/") {
                return self.page(a);
            }
        }
        if !path.starts_with("/api/") {
            return Reply::error(404, "Nothing here");
        }
        let entering = path == "/api/join" || path.starts_with("/api/peek/");
        if !self.allow(&a.visitor, if entering { 10.0 } else { 1.0 }) {
            return Reply::error(429, "Too many requests. Wait a moment.");
        }
        if a.post {
            // another site can't send JSON here, nor use the cookie
            let same = a.origin.as_ref().is_none_or(|o| o.split("://").nth(1) == a.host.as_deref());
            if !a.json || !same {
                return Reply::error(403, "Not from here");
            }
        }
        let me = a.key.as_deref().filter(|k| is_token(k)).and_then(|k| self.store.person(k));
        match (a.post, path) {
            (false, p) if p.starts_with("/api/peek/") => match self.store.peek(&p["/api/peek/".len()..]) {
                Some(v) => Reply::json(&v),
                None => Reply::error(404, "This link doesn't work any more. Ask for a new one."),
            },
            (true, "/api/join") => self.join(a, me),
            (true, "/api/sync") => match me {
                Some(me) => self.sync(a, &me),
                None => Reply::error(401, "Open your link again"),
            },
            (false, "/api/rates") => match (me, self.store.fx.latest()) {
                (None, _) => Reply::error(401, "Open your link again"),
                (_, None) => Reply::error(503, "No rates yet"),
                (_, Some(t)) => Reply::json(&json!(t)),
            },
            _ => Reply::error(404, "Nothing here"),
        }
    }

    fn page(&self, a: &Ask) -> Reply {
        let tag = format!("\"{}\"", self.page.etag);
        let r = if a.etag.as_deref().is_some_and(|t| t.trim_start_matches("W/") == tag) {
            Reply::new(304, "text/html; charset=utf-8", "")
        } else if a.gzip {
            Reply::new(200, "text/html; charset=utf-8", self.page.html_gz.clone()).with("Content-Encoding", "gzip")
        } else {
            Reply::new(200, "text/html; charset=utf-8", self.page.html.clone())
        };
        r.with("ETag", tag)
            .with("Cache-Control", "no-cache")
            .with("Vary", "Accept-Encoding")
            .with("Content-Security-Policy", self.page.csp.clone())
    }

    fn join(&self, a: &Ask, me: Option<Me>) -> Reply {
        let Ok(j) = serde_json::from_slice::<Join>(&a.body) else { return Reply::error(400, "That request couldn't be read") };
        match self.store.join(&j.link, me, j.member.as_deref(), j.name.as_deref()) {
            Ok((group, Some(key))) => Reply::json(&json!({"group": group, "key": key})).with("Set-Cookie", cookie(&key)),
            Ok((group, None)) => Reply::json(&json!({"group": group, "key": a.key})),
            Err(e) => Reply::error(409, &e.0),
        }
    }

    /// Do what the device asks, in order, then tell it what changed. One thing
    /// refused doesn't stop the rest: the device is told and drops it.
    fn sync(&self, a: &Ask, me: &Me) -> Reply {
        let Ok(s) = serde_json::from_slice::<Sync>(&a.body) else { return Reply::error(400, "That request couldn't be read") };
        if s.ops.len() > MAX_OPS {
            return Reply::error(413, "Too much at once");
        }
        let mut refused = Vec::new();
        for (i, op) in s.ops.iter().enumerate() {
            let done = match serde_json::from_value::<Op>(op.clone()) {
                Ok(op) => self.store.apply(me, &op).map_err(|e| e.0),
                Err(_) => Err("This change couldn't be read. Update the app.".to_string()),
            };
            if let Err(why) = done {
                refused.push(json!({"i": i, "why": why}));
            }
        }
        let key = a.key.clone().unwrap_or_default();
        let name = self.store.person(&key).map_or_else(|| me.name.clone(), |m| m.name);
        match self.store.changes(me, &s.since) {
            Ok((groups, gone)) => Reply::json(&json!({"key": key, "name": name, "groups": groups, "gone": gone, "refused": refused}))
                .with("Set-Cookie", cookie(&key)),
            Err(e) => {
                eprintln!("[sync] {e:#}");
                Reply::error(500, "The server had a problem")
            }
        }
    }
}

fn read(r: &mut Request, proxy: bool) -> Result<Ask, Reply> {
    let get = |r: &Request, name: &str| r.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.to_string());
    let bearer = get(r, "authorization").and_then(|v| v.strip_prefix("Bearer ").map(str::to_string));
    let from_cookie = get(r, "cookie").and_then(|c| c.split(';').find_map(|p| p.trim().strip_prefix("led=").map(str::to_string)));
    let peer = r.remote_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    let mut ask = Ask {
        post: *r.method() == Method::Post,
        path: r.url().to_string(),
        key: bearer.or(from_cookie),
        origin: get(r, "origin"),
        host: get(r, "host"),
        json: get(r, "content-type").is_some_and(|t| t.starts_with(JSON)),
        gzip: get(r, "accept-encoding").is_some_and(|e| e.contains("gzip")),
        etag: get(r, "if-none-match"),
        visitor: if proxy { get(r, "cf-connecting-ip").unwrap_or(peer) } else { peer },
        body: Vec::new(),
    };
    if !matches!(r.method(), Method::Get | Method::Post) {
        return Err(Reply::error(405, "Not here"));
    }
    if ask.post {
        r.as_reader().take(MAX_BODY + 1).read_to_end(&mut ask.body).map_err(|_| Reply::error(400, "That request couldn't be read"))?;
        if ask.body.len() as u64 > MAX_BODY {
            return Err(Reply::error(413, "Too much at once"));
        }
    }
    Ok(ask)
}

fn send(r: Request, mut reply: Reply, gzip: bool) {
    if gzip && reply.kind == JSON && reply.body.len() > 1000 {
        reply.body = page::gzip(&reply.body);
        reply = reply.with("Content-Encoding", "gzip");
    }
    if !reply.headers.iter().any(|h| h.0 == "Cache-Control") {
        reply = reply.with("Cache-Control", "no-store");
    }
    let mut out = Response::from_data(reply.body).with_status_code(reply.status);
    let always = [
        ("Content-Type", reply.kind.to_string()),
        ("X-Content-Type-Options", "nosniff".into()),
        ("Referrer-Policy", "no-referrer".into()),
        ("X-Robots-Tag", "noindex, nofollow".into()),
        ("Strict-Transport-Security", "max-age=31536000".into()),
    ];
    for (k, v) in always.into_iter().chain(reply.headers) {
        if let Ok(h) = Header::from_bytes(k, v) {
            out.add_header(h);
        }
    }
    let _ = r.respond(out);
}

/// Serve until the process ends.
pub fn serve(app: App, bind: &str) -> anyhow::Result<()> {
    let server = Arc::new(Server::http(bind).map_err(|e| anyhow::anyhow!("can't listen on {bind}: {e}"))?);
    let app = Arc::new(app);
    println!("led is on http://{bind}");
    let workers: Vec<_> = (0..WORKERS)
        .map(|_| {
            let (server, app) = (server.clone(), app.clone());
            std::thread::spawn(move || {
                while let Ok(mut r) = server.recv() {
                    let start = Instant::now();
                    let (reply, what, gzip) = match read(&mut r, app.proxy) {
                        Ok(ask) => {
                            let reply = std::panic::catch_unwind(AssertUnwindSafe(|| app.answer(&ask)))
                                .unwrap_or_else(|_| Reply::error(500, "The server had a problem"));
                            // links and keys are secrets: only the first word of a path is logged
                            let mut p = ask.path.split(['/', '?']).skip(1);
                            let what = match (p.next().unwrap_or(""), p.next()) {
                                ("api", Some(x)) => format!("/api/{x}"),
                                (x, _) => format!("/{x}"),
                            };
                            (reply, what, ask.gzip)
                        }
                        Err(reply) => (reply, "-".into(), false),
                    };
                    let status = reply.status;
                    send(r, reply, gzip);
                    if what != "/healthz" {
                        println!("{what} {status} {:.1}ms", start.elapsed().as_secs_f64() * 1000.0);
                    }
                }
            })
        })
        .collect();
    let keeper = app.clone();
    std::thread::spawn(move || {
        loop {
            keeper.store.fx.latest();
            match keeper.store.settle_rates() {
                Ok(n) if n > 0 => println!("[rates] filled in {n}"),
                Err(e) => eprintln!("[rates] {e:#}"),
                _ => {}
            }
            std::thread::sleep(std::time::Duration::from_secs(1800));
        }
    });
    for w in workers {
        let _ = w.join();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::Fx;
    use rusqlite::Connection;

    fn app() -> App {
        let fx = Fx::new(Connection::open_in_memory().unwrap(), Box::new(|_| Ok([("EUR".into(), 1.0), ("HKD".into(), 8.0)].into()))).unwrap();
        App { store: Store::new(Connection::open_in_memory().unwrap(), fx).unwrap(), page: Page::new(), proxy: false, visits: Mutex::default() }
    }

    fn post(app: &App, path: &str, key: Option<&str>, body: Value) -> (u16, Value) {
        let a = Ask { post: true, path: path.into(), key: key.map(Into::into), json: true, body: body.to_string().into_bytes(), ..Default::default() };
        let r = app.answer(&a);
        (r.status, serde_json::from_slice(&r.body).unwrap())
    }

    #[test]
    fn from_a_link_to_a_shared_dinner() {
        let app = app();
        let (ann, _) = app.store.new_person("Ann").unwrap();
        let new = json!({"op": "new_group", "group": "trip", "name": "Trip", "currency": "HKD", "me": "aaaa",
            "members": [{"id": "aaaa", "name": "Ann"}, {"id": "bbbb", "name": "Bo"}]});
        let (_, v) = post(&app, "/api/sync", Some(&ann), json!({"ops": [new, {"op": "nonsense"}]}));
        assert_eq!(v["refused"][0]["i"], 1);
        assert_eq!(v["key"], ann.as_str());
        let link = v["groups"][0]["token"].as_str().unwrap().to_string();

        let peek = app.answer(&Ask { path: format!("/api/peek/{link}"), ..Default::default() });
        assert_eq!(peek.status, 200);
        let (_, j) = post(&app, "/api/join", None, json!({"link": link, "member": "bbbb"}));
        let bo = j["key"].as_str().unwrap().to_string();
        let dinner = json!({"op": "put_entry", "group": "trip", "entry": {"id": "e001", "kind": "expense", "title": "Dinner", "amount": 1000,
            "currency": "EUR", "date": "2026-01-05", "by": "bbbb", "split": {"mode": "equal", "of": {"aaaa": 1, "bbbb": 1}}}});
        let (_, v) = post(&app, "/api/sync", Some(&bo), json!({"since": {}, "ops": [dinner]}));
        assert_eq!(v["groups"][0]["net"], json!({"aaaa": -4000, "bbbb": 4000}));
        assert_eq!(v["name"], "Bo");
        let rev = v["groups"][0]["rev"].clone();
        let (_, v) = post(&app, "/api/sync", Some(&bo), json!({"since": {"trip": rev}}));
        assert_eq!(v["groups"], json!([]));
    }

    #[test]
    fn strangers_and_other_sites_get_nothing() {
        let app = app();
        let (ann, _) = app.store.new_person("Ann").unwrap();
        for key in [None, Some("x"), Some("AAAAAAAAAAAAAAAAAAAAAA")] {
            assert_eq!(post(&app, "/api/sync", key, json!({})).0, 401);
        }
        assert_eq!(app.answer(&Ask { path: "/api/rates".into(), ..Default::default() }).status, 401);
        assert_eq!(app.answer(&Ask { path: "/api/peek/nope".into(), ..Default::default() }).status, 404);
        let mut a = Ask { post: true, path: "/api/sync".into(), key: Some(ann), json: true, body: b"{}".to_vec(), ..Default::default() };
        a.host = Some("led.example".into());
        a.origin = Some("https://led.example".into());
        assert_eq!(app.answer(&a).status, 200);
        a.origin = Some("https://evil.example".into());
        assert_eq!(app.answer(&a).status, 403);
        (a.origin, a.json) = (None, false);
        assert_eq!(app.answer(&a).status, 403);
    }

    #[test]
    fn guessing_links_is_slowed_down() {
        let app = app();
        let ask = |v: &str| app.answer(&Ask { path: "/api/peek/x".into(), visitor: v.into(), ..Default::default() }).status;
        assert!((0..20).all(|_| ask("a") == 404));
        assert_eq!(ask("a"), 429);
        assert_eq!(ask("b"), 404, "someone else isn't held up");
    }
}
