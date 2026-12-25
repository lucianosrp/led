//! Reading a Tricount from its share link, so a ledger of years moves here
//! with one paste, and stays up to date while some still use Tricount.
//!
//! Tricount has no public API: this asks the way its own app does, as other
//! open exporters do (elrandar/tricount-api describes it). It only ever reads.

use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::money::digits;
use crate::store::{Kind, is_ccy, is_day, secs_of};

const HOME: &str = "https://api.tricount.bunq.com";
/// Tricount turns away old versions of its app. LED_TRICOUNT_AGENT replaces this.
const AGENT: &str = "com.bunq.tricount.android:RELEASE:14.10.1:500004160:ANDROID:13:C";

/// Gives a Tricount's JSON for its key. Tests give their own.
pub trait Source: Send + Sync {
    fn read(&self, key: &str) -> Result<Value>;
}

impl<F: Fn(&str) -> Result<Value> + Send + Sync> Source for F {
    fn read(&self, key: &str) -> Result<Value> {
        self(key)
    }
}

/// The key in a share link, or the key itself.
pub fn key(link: &str) -> Option<String> {
    let link = link.trim();
    let path = link.split(['?', '#']).next()?.trim_end_matches('/');
    let last = path.rsplit('/').next()?;
    let ours = !link.contains('/') || link.contains("tricount.com/");
    (ours && (10..=40).contains(&last.len()) && last.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| last.to_string())
}

/// A Tricount as led understands it.
#[derive(Debug, Clone, Default)]
pub struct Book {
    pub title: String,
    pub currency: String,
    /// (their id there, name)
    pub people: Vec<(String, String)>,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub id: String,
    /// moves when the entry is changed there
    pub stamp: String,
    pub kind: Kind,
    pub title: String,
    /// what was paid, in the money it was paid in
    pub amount: i64,
    pub currency: String,
    /// what Tricount counts it as
    pub total: i64,
    pub total_currency: String,
    pub date: String,
    /// when it was added there, unix seconds
    pub at: i64,
    pub by: String,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone)]
pub struct Part {
    pub who: String,
    /// their part of `amount`, and of `total`
    pub amount: i64,
    pub total: i64,
    /// split by shares; None when it was typed as an amount
    pub shares: Option<f64>,
}

/// "-1234.5" as minor units without its sign, by the digits themselves.
fn minor(v: &Value) -> Option<(i64, String)> {
    let ccy = v["currency"].as_str().filter(|c| is_ccy(c))?.to_string();
    let text = v["value"].as_str()?.trim_start_matches(['-', '+']);
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let n = digits(&ccy) as usize;
    let mut cents = part.bytes().chain(std::iter::repeat(b'0'));
    let mut out: i64 = whole.parse().ok()?;
    for _ in 0..n {
        out = out.checked_mul(10)?.checked_add(i64::from(cents.next()?.checked_sub(b'0')?))?;
    }
    if cents.next()? >= b'5' {
        out += 1;
    }
    Some((out, ccy))
}

fn person(v: &Value) -> Option<(String, String)> {
    let m = &v["RegistryMembershipNonUser"];
    Some((member_id(m["uuid"].as_str()?), m["alias"]["display_name"].as_str().unwrap_or("Someone").to_string()))
}

fn member_id(uuid: &str) -> String {
    format!("m{}", uuid.replace('-', ""))
}

fn line(e: &Value) -> Option<Line> {
    let kind = match e["type_transaction"].as_str()? {
        "NORMAL" => Kind::Expense,
        "INCOME" => Kind::Income,
        "BALANCE" => Kind::Payment,
        _ => return None,
    };
    if e["status"].as_str().is_some_and(|s| s != "ACTIVE") {
        return None;
    }
    let (total, total_currency) = minor(&e["amount"])?;
    let (amount, currency) = minor(&e["amount_local"]).unwrap_or((total, total_currency.clone()));
    let parts: Vec<Part> = e["allocations"].as_array()?.iter().filter_map(|a| {
        let (total, _) = minor(&a["amount"])?;
        let amount = minor(&a["amount_local"]).map_or(total, |x| x.0);
        let shares = (a["type"] == "RATIO").then(|| a["share_ratio"].as_f64()).flatten();
        (total != 0 || amount != 0).then_some(Part { who: person(&a["membership"])?.0, amount, total, shares })
    }).collect();
    let day = |k: &str| e[k].as_str().and_then(|d| d.get(..10)).filter(|d| is_day(d)).map(str::to_string);
    (amount > 0 && total > 0 && !parts.is_empty()).then_some(Line {
        id: format!("t{}", e["uuid"].as_str()?.replace('-', "")),
        stamp: e["updated"].as_str().unwrap_or("").to_string(),
        kind,
        title: e["description"].as_str().unwrap_or("").to_string(),
        amount,
        currency,
        total,
        total_currency,
        // a date typed wrong ("0000-04-16") counts as the day it was added
        date: day("date").or_else(|| day("created"))?,
        at: e["created"].as_str().map_or(0, secs_of),
        by: person(&e["membership_owned"])?.0,
        parts,
    })
}

/// Make sense of the answer.
pub fn book(v: &Value) -> Result<Book> {
    let r = v["Response"].as_array().and_then(|a| a.iter().find_map(|x| x.get("Registry"))).context("no Tricount in the answer")?;
    let mut people: Vec<(String, String)> = r["memberships"].as_array().into_iter().flatten().filter_map(person).collect();
    let entries: Vec<&Value> = r["all_registry_entry"].as_array().into_iter().flatten().map(|e| &e["RegistryEntry"]).collect();
    // someone who left is still in the old entries
    for e in &entries {
        let allocated = e["allocations"].as_array().into_iter().flatten().map(|a| &a["membership"]);
        for p in allocated.chain([&e["membership_owned"]]).filter_map(person) {
            if !people.iter().any(|x| x.0 == p.0) {
                people.push(p);
            }
        }
    }
    if people.is_empty() {
        bail!("nobody is in this Tricount");
    }
    let currency = r["currency"].as_str().filter(|c| is_ccy(c)).context("the Tricount has no currency")?.to_string();
    Ok(Book { title: r["title"].as_str().unwrap_or("Tricount").to_string(), currency, people, lines: entries.into_iter().filter_map(line).collect() })
}

/// The real thing. Registers like a new phone once, then keeps that session.
pub struct Tricount {
    http: ureq::Agent,
    agent: String,
    session: Mutex<Option<Session>>,
}

#[derive(Clone)]
struct Session {
    app: String,
    token: String,
    user: i64,
}

fn uuid() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the system has no randomness");
    (b[6], b[8]) = (b[6] & 0x0f | 0x40, b[8] & 0x3f | 0x80);
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    [&h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]].join("-")
}

/// Registering wants an RSA public key of one's own. Nothing is ever signed or
/// encrypted with it, so it is just a number of the right size.
fn public_key() -> String {
    let mut n = [0u8; 256];
    getrandom::fill(&mut n).expect("the system has no randomness");
    n[0] |= 0xc0;
    n[255] |= 1;
    let mut der = vec![0x30, 0x82, 0x01, 0x0a, 0x02, 0x82, 0x01, 0x01, 0x00];
    der.extend(n);
    der.extend([0x02, 0x03, 0x01, 0x00, 0x01]);
    let body = crate::page::base64(&der);
    let lines: Vec<&str> = body.as_bytes().chunks(64).filter_map(|c| std::str::from_utf8(c).ok()).collect();
    format!("-----BEGIN RSA PUBLIC KEY-----\n{}\n-----END RSA PUBLIC KEY-----\n", lines.join("\n"))
}

impl Tricount {
    pub fn new() -> Self {
        let http = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).http_status_as_error(false).build().into();
        let agent = std::env::var("LED_TRICOUNT_AGENT").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| AGENT.into());
        Self { http, agent, session: Mutex::default() }
    }

    fn register(&self) -> Result<Session> {
        let app = uuid();
        let body = json!({"app_installation_uuid": app, "client_public_key": public_key(), "device_description": "Android"});
        let mut r = self.http.post(format!("{HOME}/v1/session-registry-installation"))
            .header("User-Agent", &self.agent).header("app-id", &app).header("X-Bunq-Client-Request-Id", uuid())
            .header("Content-Type", "application/json").send(body.to_string()).context("asking Tricount")?;
        let (status, v) = (r.status().as_u16(), answer(&mut r)?);
        if status != 200 {
            bail!("Tricount said {status}: {}", why(&v));
        }
        let find = |k: &str, f: &str| v["Response"].as_array().and_then(|a| a.iter().find_map(|x| x.get(k)?.get(f).cloned()));
        Ok(Session {
            app,
            token: find("Token", "token").and_then(|t| t.as_str().map(str::to_string)).context("Tricount gave no session")?,
            user: find("UserPerson", "id").and_then(|i| i.as_i64()).context("Tricount gave no session")?,
        })
    }

    fn ask(&self, s: &Session, key: &str) -> Result<(u16, Value)> {
        let mut r = self.http.get(format!("{HOME}/v1/user/{}/registry?public_identifier_token={key}", s.user))
            .header("User-Agent", &self.agent).header("app-id", &s.app).header("X-Bunq-Client-Request-Id", uuid())
            .header("X-Bunq-Client-Authentication", &s.token).call().context("asking Tricount")?;
        Ok((r.status().as_u16(), answer(&mut r)?))
    }
}

fn answer(r: &mut ureq::http::Response<ureq::Body>) -> Result<Value> {
    let text = r.body_mut().with_config().limit(64 << 20).read_to_string().context("reading Tricount's answer")?;
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn why(v: &Value) -> String {
    v["Error"][0]["error_description"].as_str().unwrap_or("no reason").chars().take(200).collect()
}

impl Source for Tricount {
    fn read(&self, key: &str) -> Result<Value> {
        let kept = self.session.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let fresh = kept.is_none();
        let mut s = kept.map_or_else(|| self.register(), Ok)?;
        let mut got = self.ask(&s, key)?;
        if !fresh && matches!(got.0, 401 | 403) {
            s = self.register()?;
            got = self.ask(&s, key)?;
        }
        if got.0 != 200 {
            bail!("Tricount said {}: {}", got.0, why(&got.1));
        }
        *self.session.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
        Ok(got.1)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn who(n: &str) -> Value {
        json!({"RegistryMembershipNonUser": {"uuid": format!("0000-{n}"), "alias": {"display_name": n}}})
    }

    /// One entry the way Tricount writes it: (total, paid), and each one's part.
    #[allow(clippy::too_many_arguments)]
    pub fn entry(n: u32, kind: &str, by: &str, total: (&str, &str), paid: (&str, &str), parts: &[(&str, &str, &str, Option<u32>)], stamp: &str) -> Value {
        let cash = |v: &str, c: &str| json!({"value": v, "currency": c});
        json!({"RegistryEntry": {"uuid": format!("e-{n}"), "status": "ACTIVE", "created": "2026-03-02 10:00:00.000000", "updated": stamp,
            "date": if n == 9 { "0000-04-16 00:00:00.000000" } else { "2026-03-01 09:00:00.000000" }, "description": format!("Thing {n}"), "type_transaction": kind,
            "amount": cash(total.0, total.1), "amount_local": cash(paid.0, paid.1), "membership_owned": who(by),
            "allocations": parts.iter().map(|(m, t, l, r)| {
                let mut a = json!({"membership": who(m), "amount": cash(t, total.1), "amount_local": cash(l, paid.1), "type": if r.is_some() { "RATIO" } else { "AMOUNT" }});
                if let Some(r) = r { a["share_ratio"] = json!(r); }
                a
            }).collect::<Vec<_>>()}})
    }

    pub fn registry(entries: Vec<Value>) -> Value {
        json!({"Response": [{"Registry": {"title": "Flat", "currency": "GBP", "memberships": [who("Ann"), who("Bo")], "all_registry_entry": entries}}]})
    }

    #[test]
    fn links_and_amounts_are_read_as_written() {
        for l in ["https://tricount.com/tAbc123Def456", "https://tricount.com/en/tAbc123Def456/?x=1", " tAbc123Def456 "] {
            assert_eq!(key(l).as_deref(), Some("tAbc123Def456"), "{l}");
        }
        for l in ["", "https://evil.example/tAbc123Def456", "https://tricount.com/a b", "../../etc"] {
            assert_eq!(key(l), None, "{l}");
        }
        let m = |v: &str, c: &str| minor(&json!({"value": v, "currency": c})).map(|x| x.0);
        assert_eq!(m("-1234.5", "GBP"), Some(123_450));
        assert_eq!(m("-1800.00", "JPY"), Some(1800));
        assert_eq!(m("0.29", "EUR"), Some(29));
        assert_eq!(m("1.005", "EUR"), Some(101));
        assert_eq!(m("x", "EUR"), None);
        assert_eq!(uuid().len(), 36);
        assert!(public_key().lines().count() == 8, "{}", public_key());
    }

    #[test]
    fn a_wrong_date_counts_as_the_day_it_was_added() {
        let b = book(&registry(vec![entry(9, "NORMAL", "Ann", ("-1.00", "GBP"), ("-1.00", "GBP"), &[("Bo", "-1.00", "-1.00", Some(1))], "a")])).unwrap();
        assert_eq!(b.lines[0].date, "2026-03-02");
        assert_eq!(b.people.len(), 2);
    }
}
