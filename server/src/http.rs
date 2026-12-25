//! The HTTP side: a few worker threads on tiny_http, meant to sit behind a
//! proxy that speaks HTTPS, and what happens in the background.

use std::io::Read;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::{Duration, Instant};

use led_core::day::today;
use tiny_http::{Header, Method, Request, Response, Server};

use crate::api::{App, Ask, JSON, Reply};
use crate::page;

const WORKERS: usize = 8;
const MAX_BODY: u64 = 1024 * 1024;

fn read(r: &mut Request, proxy: bool) -> Result<Ask, Reply> {
    let get = |r: &Request, name: &str| {
        r.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.to_string())
    };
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

/// The first word or two of a path: links and keys are secrets, so no more of it is logged.
fn what(path: &str) -> String {
    let mut p = path.split(['/', '?']).skip(1);
    match (p.next().unwrap_or(""), p.next()) {
        ("api", Some(x)) => format!("/api/{x}"),
        (x, _) => format!("/{x}"),
    }
}

fn handle(app: &App, mut r: Request) {
    let start = Instant::now();
    let (reply, what, gzip) = match read(&mut r, app.proxy) {
        Ok(ask) => {
            let reply = std::panic::catch_unwind(AssertUnwindSafe(|| app.answer(&ask)));
            (reply.unwrap_or_else(|_| Reply::error(500, "The server had a problem")), what(&ask.path), ask.gzip)
        }
        Err(reply) => (reply, "-".into(), false),
    };
    let status = reply.status;
    send(r, reply, gzip);
    if what != "/healthz" {
        println!("{what} {status} {:.1}ms", start.elapsed().as_secs_f64() * 1000.0);
    }
}

/// Do something now and then, for as long as the server runs.
fn every(secs: u64, app: &Arc<App>, job: fn(&App)) {
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            if std::panic::catch_unwind(AssertUnwindSafe(|| job(&app))).is_err() {
                eprintln!("[jobs] one failed; it runs again later");
            }
            std::thread::sleep(Duration::from_secs(secs));
        }
    });
}

/// Today's rates, and those that entries still wait for.
fn keep_rates(app: &App) {
    app.store.fx.latest();
    match app.store.settle_rates() {
        Ok(n) if n > 0 => println!("[rates] filled in {n}"),
        Err(e) => eprintln!("[rates] {e:#}"),
        _ => {}
    }
}

/// The rent, on the day it is due.
fn add_due(app: &App) {
    match app.store.add_due(&today()) {
        Ok(n) if n > 0 => println!("[repeat] added {n}"),
        Err(e) => eprintln!("[repeat] {}", e.0),
        _ => {}
    }
}

/// The Tricounts someone is looking at.
fn follow_tricounts(app: &App) {
    for (group, key) in app.store.wanted_tricounts() {
        match app.read_again(&group, &key) {
            Ok(c) => println!("[tricount] {} new, {} changed, {} gone", c.added, c.changed, c.removed),
            Err(e) => eprintln!("[tricount] {}", e.0),
        }
    }
}

/// Serve until the process ends.
pub fn serve(app: App, bind: &str) -> anyhow::Result<()> {
    let server = Arc::new(Server::http(bind).map_err(|e| anyhow::anyhow!("can't listen on {bind}: {e}"))?);
    let app = Arc::new(app);
    println!("led is on http://{bind}");
    every(1800, &app, keep_rates);
    every(10, &app, follow_tricounts);
    every(60, &app, add_due);
    let workers: Vec<_> = (0..WORKERS)
        .map(|_| {
            let (server, app) = (server.clone(), app.clone());
            std::thread::spawn(move || {
                while let Ok(r) = server.recv() {
                    handle(&app, r);
                }
            })
        })
        .collect();
    for w in workers {
        let _ = w.join();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_stay_out_of_the_log() {
        assert_eq!(what("/u/AAAAAAAAAAAAAAAAAAAAAA/app.webmanifest"), "/u");
        assert_eq!(what("/api/peek/AAAAAAAAAAAAAAAAAAAAAA"), "/api/peek");
        assert_eq!((what("/api/groups?trip=3"), what("/")), ("/api/groups".into(), "/".into()));
    }
}
