//! Exchange rates by day, kept. A day's table is stored for good once the day
//! is over; today's is refreshed a few times a day.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::Result;
use led_core::day::{day_of, now, today};
use led_core::rates::{Source, Table, cross};
use rusqlite::{Connection, OptionalExtension, params};

const FRESH: i64 = 4 * 3600;
/// More missing days than this are asked for in one go.
const MANY: usize = 12;

pub struct Fx {
    db: Mutex<Connection>,
    source: Box<dyn Source>,
    seen: Mutex<BTreeMap<String, Arc<Table>>>,
    /// days asked for in one go: only the currencies that were needed, so not stored
    part: Mutex<BTreeMap<String, Table>>,
}

/// A rate, and whether it is that day's own ("day") or the closest we have ("near").
#[derive(Debug, Clone, PartialEq)]
pub struct Rate {
    pub rate: f64,
    pub src: &'static str,
}

/// A request that failed while holding this must not take the rates down with it.
fn hold<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Fx {
    pub fn new(db: Connection, source: Box<dyn Source>) -> Result<Self> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS rates(day TEXT PRIMARY KEY, at INTEGER NOT NULL, doc TEXT NOT NULL);")?;
        Ok(Self { db: Mutex::new(db), source, seen: Mutex::default(), part: Mutex::default() })
    }

    fn stored(&self, day: &str) -> Option<(i64, Table)> {
        let row: Option<(i64, String)> =
            hold(&self.db).query_row("SELECT at, doc FROM rates WHERE day = ?1", [day], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok()?;
        row.and_then(|(at, doc)| Some((at, serde_json::from_str(&doc).ok()?)))
    }

    /// Ask the source for a day and keep the answer.
    fn fetch(&self, day: &str) -> Option<Table> {
        match self.source.day(day) {
            Ok(t) if !t.is_empty() => {
                let doc = serde_json::to_string(&t).ok()?;
                let _ = hold(&self.db).execute("INSERT OR REPLACE INTO rates(day, at, doc) VALUES (?1, ?2, ?3)", params![day, now(), doc]);
                Some(t)
            }
            Ok(_) => None,
            Err(e) => {
                eprintln!("[rates] {day}: {e:#}");
                None
            }
        }
    }

    /// The day's table, fetched if need be. None when it can't be had now.
    pub fn table(&self, day: &str) -> Option<Arc<Table>> {
        let today = today();
        let day = day.min(&today);
        if let Some(t) = hold(&self.seen).get(day) {
            return Some(t.clone());
        }
        let over = |at: i64| day_of(at).as_str() > day;
        let (at, table) = match self.stored(day) {
            Some((at, t)) if over(at) || now() - at < FRESH => (at, t),
            old => self.fetch(day).map(|t| (now(), t)).or(old)?,
        };
        let table = Arc::new(table);
        // a day that is over doesn't change any more
        if over(at) {
            let mut seen = hold(&self.seen);
            if seen.len() > 400 {
                seen.clear();
            }
            seen.insert(day.to_string(), table.clone());
        }
        Some(table)
    }

    /// Have the rates between these currencies for all these days: a ledger of
    /// some years is one request, not one a day.
    pub fn tables(&self, days: &BTreeSet<String>, ccys: &BTreeSet<String>) {
        let today = today();
        let missing: Vec<&String> = days.iter().filter(|d| **d < today && self.stored(d).is_none()).collect();
        if missing.len() > MANY {
            match self.source.span(missing[0], missing[missing.len() - 1], ccys) {
                Ok(t) if !t.is_empty() => {
                    *hold(&self.part) = t;
                    self.table(&today);
                    return;
                }
                Ok(_) => {}
                Err(e) => eprintln!("[rates] {} days: {e:#}", missing.len()),
            }
        }
        for day in days {
            self.table(day);
        }
    }

    /// The stored table closest to a day.
    fn nearest(&self, day: &str) -> Option<Table> {
        let doc: Option<String> = hold(&self.db)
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
        // it is already tomorrow somewhere
        let today = today();
        let day = day.min(&today);
        let own = self.stored(day).and_then(|(_, t)| cross(&t, from, to));
        let own = own.or_else(|| hold(&self.part).get(day).and_then(|t| cross(t, from, to)));
        match own {
            Some(rate) => Some(Rate { rate, src: "day" }),
            None => self.nearest(day).and_then(|t| cross(&t, from, to)).map(|rate| Rate { rate, src: "near" }),
        }
    }

    /// The latest table, for the page's previews.
    pub fn latest(&self) -> Option<Table> {
        self.table(&today()).map(|t| (*t).clone()).or_else(|| self.nearest(&today()))
    }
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
            Box::new(|day: &str| {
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

    #[test]
    fn years_of_days_are_one_request() {
        struct Many(AtomicUsize);
        impl Source for &'static Many {
            fn day(&self, _: &str) -> Result<Table> {
                anyhow::bail!("one at a time")
            }
            fn span(&self, from: &str, to: &str, ccys: &BTreeSet<String>) -> Result<BTreeMap<String, Table>> {
                self.0.fetch_add(1, Ordering::SeqCst);
                assert_eq!((from, to, ccys.len()), ("2025-01-01", "2025-01-28", 2));
                Ok((1..=28).map(|d| (format!("2025-01-{d:02}"), [("GBP".into(), 0.5), ("HKD".into(), f64::from(d))].into())).collect())
            }
        }
        static MANY: Many = Many(AtomicUsize::new(0));
        let fx = Fx::new(Connection::open_in_memory().unwrap(), Box::new(&MANY)).unwrap();
        fx.tables(&(1..=28).map(|d| format!("2025-01-{d:02}")).collect(), &["GBP".to_string(), "HKD".to_string()].into());
        assert_eq!(fx.rate("GBP", "HKD", "2025-01-10").unwrap(), Rate { rate: 20.0, src: "day" });
        assert_eq!(MANY.0.load(Ordering::SeqCst), 1);
    }
}
