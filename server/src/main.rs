//! led: shared expenses for friends. One small server with a web page that
//! installs like an app. See README.md.

mod fx;
mod http;
mod mirror;
mod money;
mod page;
mod store;
mod tricount;

use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{Context, Result, bail};

const USAGE: &str = "led-server serve  [--bind 127.0.0.1:8790] [--data DIR] [--proxy]
led-server invite NAME [--url https://led.example] [--data DIR]   a personal link for someone new
led-server backup FILE [--data DIR]                               a copy of the database

LED_BIND, LED_DATA, LED_URL and LED_PROXY=1 say the same.
--proxy: trust CF-Connecting-IP. Only when nothing but Cloudflare's tunnel can reach the port.";

fn main() {
    if let Err(e) = run() {
        eprintln!("led-server: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_default();
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let mut bind = env("LED_BIND").unwrap_or_else(|| "127.0.0.1:8790".into());
    let mut data = env("LED_DATA").map_or_else(|| PathBuf::from("led-data"), PathBuf::from);
    let mut url = env("LED_URL").unwrap_or_else(|| "http://127.0.0.1:8790".into());
    let mut proxy = env("LED_PROXY").is_some_and(|v| v == "1");
    let mut word = None;
    while let Some(a) = args.next() {
        let mut value = || args.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--bind" => bind = value()?,
            "--data" => data = value()?.into(),
            "--url" => url = value()?,
            "--proxy" => proxy = true,
            _ if !a.starts_with('-') && word.is_none() => word = Some(a),
            _ => bail!("what is {a}?\n\n{USAGE}"),
        }
    }
    if !matches!(cmd.as_str(), "serve" | "invite" | "backup") {
        println!("{USAGE}");
        return Ok(());
    }
    make_private(&data)?;
    let path = data.join("led.db");
    let store = store::Store::new(store::open(&path)?, fx::Fx::new(store::open(&path)?, fx::frankfurter())?)?;
    match cmd.as_str() {
        "serve" => {
            let tricount = Box::new(tricount::Tricount::new());
            http::serve(http::App { store, page: page::Page::new(), proxy, visits: Mutex::default(), looked: Mutex::default(), tricount }, &bind)
        }
        "invite" => {
            let (key, _) = store.new_person(&word.context("say a name")?)?;
            println!("{}/u/{key}", url.trim_end_matches('/'));
            eprintln!("This link is their password: send it only to them.");
            Ok(())
        }
        _ => {
            let to = word.context("say a file")?;
            store::open(&path)?.execute("VACUUM INTO ?1", [&to]).context("copying the database")?;
            println!("{to}");
            Ok(())
        }
    }
}

/// The data folder, readable by this user only.
fn make_private(dir: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("can't make {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // a mounted folder may belong to someone else; then it is theirs to protect
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}
