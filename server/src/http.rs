//! The HTTP side: a few worker threads on tiny_http, meant to sit behind a
//! proxy that speaks HTTPS.
//!
//! GET  /, /g/{link}, /u/{key}      the page (it reads the address itself)
//! GET  /sw.js, /icon-*.png, /app.webmanifest, /u/{key}/app.webmanifest, /healthz
//! GET  /api/peek/{link}            a group's name and people, before joining
//! POST /api/join                   take a seat: {link, member | name}
//! POST /api/sync                   {since: {group: rev}, ops: [...]} -> what changed
//! GET  /api/groups?{group}={rev}   the same without changing anything, for other programs
//! GET  /api/rates                  the latest rates, for previews
//! POST /api/tricount               {link}: what is in it; {link, group, me}: make a group
//!                                  of it; {group}: read that group's again, now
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

use crate::money;
use crate::page::{self, Page};
use crate::store::{Me, Op, Refused, Store};
use crate::tricount::{self, Book};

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
    pub tricount: Box<dyn tricount::Source>,
    /// the last one looked at, until a group is made of it
    pub looked: Mutex<Option<(String, Book)>>,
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

#[derive(Deserialize)]
struct Bring {
    link: Option<String>,
    group: Option<String>,
    me: Option<String>,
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
            (true, "/api/tricount") => match me {
                Some(_) if !self.allow(&a.visitor, 20.0) => Reply::error(429, "Too many requests. Wait a moment."),
                Some(me) => self.bring(a, &me).unwrap_or_else(|e| Reply::error(409, &e.0)),
                None => Reply::error(401, "Open your link again"),
            },
            (false, "/api/groups") => match me {
                Some(me) => self.groups(a, &me),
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

    fn book(&self, key: &str) -> Result<Book, Refused> {
        self.tricount.read(key).and_then(|v| tricount::book(&v)).map_err(|e| {
            eprintln!("[tricount] {e:#}");
            Refused(format!("Tricount couldn't be read. {e}"))
        })
    }

    fn bring(&self, a: &Ask, me: &Me) -> Result<Reply, Refused> {
        let Ok(q) = serde_json::from_slice::<Bring>(&a.body) else { return Ok(Reply::error(400, "That request couldn't be read")) };
        let changed = |c: crate::mirror::Changed| json!({"added": c.added, "changed": c.changed, "removed": c.removed});
        let Some(link) = q.link else {
            let group = q.group.unwrap_or_default();
            let key = self.store.tricount_of(me, &group)?;
            return Ok(Reply::json(&changed(self.read_again(&group, &key)?)));
        };
        let key = tricount::key(&link).ok_or_else(|| Refused("That isn't a Tricount link. It looks like tricount.com/t…".into()))?;
        let kept = self.looked.lock().unwrap_or_else(|e| e.into_inner()).take().filter(|(k, _)| *k == key).map(|x| x.1);
        let book = match kept {
            Some(b) => b,
            None => self.book(&key)?,
        };
        if let (Some(group), Some(mine)) = (q.group, q.me) {
            let done = self.store.adopt(me, &group, &key, &mine, &book)?;
            return Ok(Reply::json(&changed(done)));
        }
        let people: Vec<Value> = book.people.iter().map(|(id, name)| json!({"id": id, "name": name})).collect();
        let about = json!({"title": book.title, "currency": book.currency, "people": people, "entries": book.lines.len()});
        *self.looked.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, book));
        Ok(Reply::json(&about))
    }

    /// Read a group's Tricount and bring the group in line with it.
    fn read_again(&self, group: &str, key: &str) -> Result<crate::mirror::Changed, Refused> {
        let done = self.book(key).and_then(|b| self.store.mirror(group, &b));
        self.store.read_tricount(group, done.as_ref().err().map(|e| e.0.as_str()))?;
        done
    }

    /// A person's groups for another program that only reads. It gets no links,
    /// so what it keeps lets nobody in, and the decimals each currency has.
    fn groups(&self, a: &Ask, me: &Me) -> Reply {
        let asked = a.path.split_once('?').map_or("", |q| q.1);
        let since = asked.split('&').filter_map(|p| p.split_once('=')).filter_map(|(g, r)| Some((g.to_string(), r.parse().ok()?))).collect();
        self.store.want_tricounts(me.id);
        match self.store.changes(me, &since) {
            Ok((mut groups, gone)) => {
                let mut digits = BTreeMap::new();
                for g in groups.iter_mut().filter_map(Value::as_object_mut) {
                    g.remove("token");
                    let of_entries = g["entries"].as_array().into_iter().flatten().filter_map(|e| e["currency"].as_str());
                    for c in g["currency"].as_str().into_iter().chain(of_entries) {
                        digits.entry(c.to_string()).or_insert_with(|| money::digits(c));
                    }
                }
                Reply::json(&json!({"name": me.name, "groups": groups, "gone": gone, "digits": digits}))
            }
            Err(e) => {
                eprintln!("[groups] {e:#}");
                Reply::error(500, "The server had a problem")
            }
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
        self.store.want_tricounts(me.id);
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
    let reader = app.clone();
    std::thread::spawn(move || {
        loop {
            for (group, key) in reader.store.wanted_tricounts() {
                match reader.read_again(&group, &key) {
                    Ok(c) => println!("[tricount] {} new, {} changed, {} gone", c.added, c.changed, c.removed),
                    Err(e) => eprintln!("[tricount] {}", e.0),
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(10));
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
        let fx = Fx::new(Connection::open_in_memory().unwrap(), Box::new(|_: &str| Ok([("EUR".into(), 1.0), ("HKD".into(), 8.0)].into()))).unwrap();
        App { store: Store::new(Connection::open_in_memory().unwrap(), fx).unwrap(), page: Page::new(), proxy: false, visits: Mutex::default(), looked: Mutex::default(), tricount: Box::new(tricounts) }
    }

    fn tricounts(key: &str) -> anyhow::Result<Value> {
        use crate::tricount::tests::{entry, registry};
        anyhow::ensure!(key == "tAbc123Def456", "Tricount said 404");
        Ok(registry(vec![entry(1, "NORMAL", "Ann", ("-10.00", "GBP"), ("-10.00", "GBP"), &[("Bo", "-10.00", "-10.00", Some(1))], "a")]))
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
    fn another_program_reads_without_links() {
        let app = app();
        let (ann, _) = app.store.new_person("Ann").unwrap();
        let new = json!({"op": "new_group", "group": "trip", "name": "Trip", "currency": "JPY", "me": "aaaa",
            "members": [{"id": "aaaa", "name": "Ann"}, {"id": "bbbb", "name": "Bo"}]});
        let dinner = json!({"op": "put_entry", "group": "trip", "entry": {"id": "e001", "kind": "expense", "title": "Dinner", "amount": 1000,
            "currency": "JPY", "date": "2026-01-05", "by": "aaaa", "split": {"mode": "equal", "of": {"aaaa": 1, "bbbb": 1}}}});
        post(&app, "/api/sync", Some(&ann), json!({"ops": [new, dinner]}));
        let get = |key: Option<&str>, q: &str| {
            let r = app.answer(&Ask { path: format!("/api/groups{q}"), key: key.map(Into::into), ..Default::default() });
            assert!(r.headers.iter().all(|h| h.0 != "Set-Cookie"));
            (r.status, serde_json::from_slice::<Value>(&r.body).unwrap())
        };
        assert_eq!(get(None, "").0, 401);
        let (status, v) = get(Some(&ann), "");
        let g = &v["groups"][0];
        assert_eq!((status, g["net"]["aaaa"].clone(), g["me"].clone()), (200, json!(500), json!("aaaa")));
        assert_eq!(v["digits"], json!({"JPY": 0}), "how to read its whole units");
        assert_eq!(g["entries"][0]["title"], "Dinner");
        assert!(g.get("token").is_none() && !v.to_string().contains(&ann), "nothing in it lets anyone in");
        let (_, v) = get(Some(&ann), &format!("?trip={}&old=3&x", g["rev"]));
        assert_eq!((v["groups"].clone(), v["gone"].clone()), (json!([]), json!(["old"])));
    }

    #[test]
    fn a_tricount_link_becomes_a_group() {
        let app = app();
        let (ann, _) = app.store.new_person("Ann").unwrap();
        let ask = |key: Option<&str>, v: Value| post(&app, "/api/tricount", key, v);
        assert_eq!(ask(None, json!({"link": "https://tricount.com/tAbc123Def456"})).0, 401);
        assert_eq!(ask(Some(&ann), json!({"link": "https://evil.example/tAbc123Def456"})).0, 409);
        assert!(ask(Some(&ann), json!({"link": "https://tricount.com/tNotThereAtAll"})).1["error"].as_str().unwrap().contains("404"));
        let (_, v) = ask(Some(&ann), json!({"link": "https://tricount.com/tAbc123Def456"}));
        assert_eq!((v["title"].clone(), v["entries"].clone(), v["people"][1]["name"].clone()), (json!("Flat"), json!(1), json!("Bo")));
        let (s, v) = ask(Some(&ann), json!({"link": "https://tricount.com/tAbc123Def456", "group": "flat", "me": "m0000Ann"}));
        assert_eq!((s, v), (200, json!({"added": 1, "changed": 0, "removed": 0})));
        assert_eq!(ask(Some(&ann), json!({"group": "flat"})), (200, json!({"added": 0, "changed": 0, "removed": 0})));
        let (eve, _) = app.store.new_person("Eve").unwrap();
        assert_eq!(ask(Some(&eve), json!({"group": "flat"})).0, 409);
        let (_, v) = post(&app, "/api/sync", Some(&ann), json!({}));
        assert_eq!(v["groups"][0]["net"], json!({"m0000Ann": 1000, "m0000Bo": -1000}));
        assert!(!v.to_string().contains("tAbc123Def456"), "the Tricount's link stays on the server");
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
