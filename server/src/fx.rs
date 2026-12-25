//! Exchange rates by day, from Frankfurter (central banks, about 160
//! currencies, no key). A day's table is kept for good; today's is refreshed a
//! few times a day. Only a date ever leaves this server.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;

use crate::store::{now, today};

/// How many of each currency one euro buys.
pub type Table = BTreeMap<String, f64>;

/// Asks a source for a day's table. Tests give their own.
pub type Source = Box<dyn Fn(&str) -> Result<Table> + Send + Sync>;

const FRESH: i64 = 4 * 3600;

pub struct Fx {
    db: Mutex<Connection>,
    source: Source,
    seen: Mutex<BTreeMap<String, Arc<Table>>>,
}

/// A rate, and whether it is that day's own ("day") or the closest we have ("near").
#[derive(Debug, Clone, PartialEq)]
pub struct Rate {
    pub rate: f64,
    pub src: &'static str,
}

impl Fx {
    pub fn new(db: Connection, source: Source) -> Result<Self> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS rates(day TEXT PRIMARY KEY, at INTEGER NOT NULL, doc TEXT NOT NULL);")?;
        Ok(Self { db: Mutex::new(db), source, seen: Mutex::default() })
    }

    fn stored(&self, day: &str) -> Option<(i64, Table)> {
        let db = self.db.lock().unwrap();
        let row: Option<(i64, String)> = db
            .query_row("SELECT at, doc FROM rates WHERE day = ?1", [day], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .ok()?;
        row.and_then(|(at, doc)| Some((at, serde_json::from_str(&doc).ok()?)))
    }

    /// The day's table, fetched if need be. None when it can't be had now.
    pub fn table(&self, day: &str) -> Option<Arc<Table>> {
        let today = today();
        let day = if day > today.as_str() { today.as_str() } else { day };
        if day != today
            && let Some(t) = self.seen.lock().unwrap().get(day) {
                return Some(t.clone());
            }
        let stored = self.stored(day);
        // taken after the day was over, or not long ago
        let good = stored.as_ref().is_some_and(|(at, _)| crate::store::day_of(*at).as_str() > day || now() - at < FRESH);
        let table = if good {
            stored.map(|s| s.1)
        } else {
            match (self.source)(day) {
                Ok(t) if !t.is_empty() => {
                    let doc = serde_json::to_string(&t).ok()?;
                    let db = self.db.lock().unwrap();
                    let _ = db.execute("INSERT OR REPLACE INTO rates(day, at, doc) VALUES (?1, ?2, ?3)", params![day, now(), doc]);
                    Some(t)
                }
                Ok(_) => stored.map(|s| s.1),
                Err(e) => {
                    eprintln!("[rates] {day}: {e:#}");
                    stored.map(|s| s.1)
                }
            }
        }?;
        let table = Arc::new(table);
        if day != today {
            let mut seen = self.seen.lock().unwrap();
            if seen.len() > 400 {
                seen.clear();
            }
            seen.insert(day.to_string(), table.clone());
        }
        Some(table)
    }

    /// The stored table closest to a day.
    fn nearest(&self, day: &str) -> Option<Table> {
        let db = self.db.lock().unwrap();
        let doc: Option<String> = db
            .query_row("SELECT doc FROM rates ORDER BY abs(julianday(day) - julianday(?1)) LIMIT 1", [day], |r| r.get(0))
            .optional()
            .ok()?;
        serde_json::from_str(&doc?).ok()
    }

    /// How many `to` one `from` bought that day, from what is stored: call
    /// [`Fx::table`] first, which may ask the source.
    pub fn rate(&self, from: &str, to: &str, day: &str) -> Option<Rate> {
        if from == to {
            return Some(Rate { rate: 1.0, src: "same" });
        }
        let cross = |t: &Table| Some(t.get(to)? / t.get(from)?).filter(|r| r.is_finite() && *r > 0.0);
        // it is already tomorrow somewhere
        let today = today();
        let day = if day > today.as_str() { today.as_str() } else { day };
        if let Some(rate) = self.stored(day).and_then(|(_, t)| cross(&t)) {
            return Some(Rate { rate, src: "day" });
        }
        self.nearest(day).and_then(|t| cross(&t)).map(|rate| Rate { rate, src: "near" })
    }

    /// The latest table, for the page's previews.
    pub fn latest(&self) -> Option<Table> {
        self.table(&today()).map(|t| (*t).clone()).or_else(|| self.nearest(&today()))
    }
}

/// Frankfurter's day table.
pub fn frankfurter() -> Source {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(4))).build().into();
    Box::new(move |day| {
        #[derive(Deserialize)]
        struct Row {
            quote: String,
            rate: f64,
        }
        let url = format!("https://api.frankfurter.dev/v2/rates?base=EUR&date={day}");
        let text = agent.get(&url).call().context("asking for rates")?.body_mut().read_to_string()?;
        let rows: Vec<Row> = serde_json::from_str(&text).context("reading rates")?;
        let mut t: Table = rows.into_iter().filter(|r| r.quote.len() == 3 && r.rate > 0.0).map(|r| (r.quote, r.rate)).collect();
        if !t.is_empty() {
            t.insert("EUR".into(), 1.0);
        }
        Ok(t)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_day_is_asked_for_once_and_a_dead_source_uses_the_closest() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        let fx = Fx::new(
            Connection::open_in_memory().unwrap(),
            Box::new(|day| {
                ASKED.fetch_add(1, Ordering::SeqCst);
                anyhow::ensure!(day == "2026-01-05", "down");
                Ok([("EUR".into(), 1.0), ("HKD".into(), 8.0), ("JPY".into(), 160.0)].into())
            }),
        )
        .unwrap();
        assert_eq!(fx.rate("HKD", "HKD", "2026-01-05").unwrap(), Rate { rate: 1.0, src: "same" });
        assert!(fx.table("2026-01-05").is_some());
        assert_eq!(fx.rate("JPY", "HKD", "2026-01-05").unwrap(), Rate { rate: 0.05, src: "day" });
        assert_eq!(fx.rate("HKD", "JPY", "2026-01-05").unwrap().rate, 20.0);
        assert!(fx.table("2026-01-05").is_some());
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
        assert!(fx.table("2026-01-09").is_none());
        assert_eq!(fx.rate("JPY", "HKD", "2026-01-09").unwrap(), Rate { rate: 0.05, src: "near" });
        assert_eq!(fx.rate("XXX", "HKD", "2026-01-05"), None);
    }
}
