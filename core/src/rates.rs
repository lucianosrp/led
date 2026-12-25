//! Exchange rates by day from Frankfurter: central banks, about 160 currencies,
//! no key. Nothing but days and currency codes is ever sent.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Deserialize;

/// How many of each currency one euro buys.
pub type Table = BTreeMap<String, f64>;

/// How many `to` one `from` buys, by a day's table.
pub fn cross(t: &Table, from: &str, to: &str) -> Option<f64> {
    Some(t.get(to)? / t.get(from)?).filter(|r| r.is_finite() && *r > 0.0)
}

/// Where rates come from. Tests give a function of the day.
pub trait Source: Send + Sync {
    fn day(&self, day: &str) -> Result<Table>;
    /// Many days at once, for these currencies only.
    fn span(&self, _from: &str, _to: &str, _ccys: &BTreeSet<String>) -> Result<BTreeMap<String, Table>> {
        Ok(BTreeMap::new())
    }
}

impl<F: Fn(&str) -> Result<Table> + Send + Sync> Source for F {
    fn day(&self, day: &str) -> Result<Table> {
        self(day)
    }
}

pub struct Frankfurter(ureq::Agent);

impl Default for Frankfurter {
    fn default() -> Self {
        Self(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(8))).build().into())
    }
}

impl Frankfurter {
    fn ask(&self, query: &str) -> Result<BTreeMap<String, Table>> {
        #[derive(Deserialize)]
        struct Row {
            date: String,
            quote: String,
            rate: f64,
        }
        let url = format!("https://api.frankfurter.dev/v2/rates?base=EUR&{query}");
        let text = self.0.get(&url).call().context("asking for rates")?.body_mut().with_config().limit(32 << 20).read_to_string()?;
        let rows: Vec<Row> = serde_json::from_str(&text).context("reading rates")?;
        let mut out: BTreeMap<String, Table> = BTreeMap::new();
        for r in rows.into_iter().filter(|r| r.quote.len() == 3 && r.rate > 0.0) {
            out.entry(r.date).or_insert_with(|| [("EUR".into(), 1.0)].into()).insert(r.quote, r.rate);
        }
        Ok(out)
    }
}

impl Source for Frankfurter {
    fn day(&self, day: &str) -> Result<Table> {
        // each currency's own latest day may differ, so all of them count
        Ok(self.ask(&format!("date={day}"))?.into_values().flatten().collect())
    }

    fn span(&self, from: &str, to: &str, ccys: &BTreeSet<String>) -> Result<BTreeMap<String, Table>> {
        let quotes: Vec<&str> = ccys.iter().map(String::as_str).filter(|c| *c != "EUR").collect();
        self.ask(&format!("from={from}&to={to}&quotes={}", quotes.join(",")))
    }
}
