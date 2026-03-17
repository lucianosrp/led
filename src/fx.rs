use std::collections::HashMap;

use anyhow::{Context, Result};
use turso::Connection;

const FRANKFURTER_BASE: &str = "https://api.frankfurter.dev/v1";

const FX_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS fx_rates (
    date TEXT NOT NULL,
    base TEXT NOT NULL,
    quote TEXT NOT NULL,
    rate REAL NOT NULL,
    PRIMARY KEY (date, base, quote)
)";

pub async fn init_fx_table(conn: &Connection) -> Result<()> {
    conn.execute(FX_SCHEMA, ()).await?;
    Ok(())
}

pub async fn status(conn: &Connection) -> Result<()> {
    // Total rates
    let mut rows = conn
        .query("SELECT COUNT(*) FROM fx_rates", ())
        .await?;
    let total: i64 = match rows.next().await? {
        Some(row) => row.get(0)?,
        None => 0,
    };

    if total == 0 {
        println!("No FX data stored. Use `led fx pull EURUSD 2025` to fetch rates.");
        return Ok(());
    }

    println!("FX rates: {} total", total);
    println!();

    // Per-pair summary: pair, count, date range
    let mut rows = conn
        .query(
            "SELECT base || '/' || quote, COUNT(*), MIN(date), MAX(date) FROM fx_rates GROUP BY base, quote ORDER BY base, quote",
            (),
        )
        .await?;

    println!("{:<10} {:>6}  Range", "Pair", "Days");
    println!("{:<10} {:>6}  -----", "----", "----");
    while let Some(row) = rows.next().await? {
        let pair: String = row.get(0)?;
        let count: i64 = row.get(1)?;
        let min_date: String = row.get(2)?;
        let max_date: String = row.get(3)?;
        println!("{:<10} {:>6}  {} → {}", pair, count, min_date, max_date);
    }

    // DB file size
    let home = std::env::var("HOME").unwrap_or_default();
    let db_path = std::path::Path::new(&home).join(".led/ledger.db");
    if let Ok(meta) = std::fs::metadata(&db_path) {
        let size = meta.len();
        let (val, unit) = if size >= 1_048_576 {
            (size as f64 / 1_048_576.0, "MB")
        } else {
            (size as f64 / 1024.0, "KB")
        };
        println!("\nDB size: {:.1} {}", val, unit);
    }

    Ok(())
}

/// Fetch and store historical rates for a currency pair over a date range.
/// pair: e.g. "EURUSD" (base=EUR, quote=USD)
/// from: "2021-01-01"
/// to: "2021-12-31" or "now"
pub async fn pull(conn: &Connection, pair: &str, from: &str, to: &str) -> Result<u64> {
    if pair.len() != 6 {
        anyhow::bail!("Currency pair must be 6 characters (e.g. EURUSD), got '{}'", pair);
    }

    let base = pair[..3].to_uppercase();
    let quote = pair[3..].to_uppercase();

    let to_date = if to == "now" {
        String::new() // frankfurter treats open-ended range as "to present"
    } else {
        to.to_string()
    };

    let url = format!(
        "{}/{}..{}?base={}&symbols={}",
        FRANKFURTER_BASE, from, to_date, base, quote
    );

    let resp: FrankfurterTimeSeries = reqwest::get(&url)
        .await
        .context("Failed to fetch rates")?
        .error_for_status()
        .context("Frankfurter API error")?
        .json()
        .await
        .context("Failed to parse response")?;

    let mut count = 0u64;
    for (date, rates) in &resp.rates {
        if let Some(&rate) = rates.get(&quote) {
            conn.execute(
                "INSERT OR REPLACE INTO fx_rates (date, base, quote, rate) VALUES (?1, ?2, ?3, ?4)",
                turso::params![date.clone(), base.clone(), quote.clone(), rate],
            )
            .await?;
            count += 1;
        }
    }

    Ok(count)
}

/// Pre-fetch all missing rates in bulk using the in-memory cache to determine gaps.
pub async fn ensure_rates(
    conn: &Connection,
    cache: &RateCache,
    target: &str,
    needed: &[(String, String)],
) -> Result<()> {
    let target = target.to_uppercase();

    // Use in-memory cache to find what's missing — no DB queries
    let mut symbols: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut min_date: Option<&str> = None;
    let mut max_date: Option<&str> = None;
    let mut has_missing = false;

    for (currency, date) in needed {
        let currency_upper = currency.to_uppercase();
        if currency_upper == target {
            continue;
        }
        let date = &date[..10];
        if cache.get_rate(&currency_upper, &target, date).is_none() {
            has_missing = true;
            if currency_upper != "EUR" {
                symbols.insert(currency_upper);
            }
            if target != "EUR" {
                symbols.insert(target.clone());
            }
            min_date = Some(match min_date {
                Some(m) if m < date => m,
                _ => date,
            });
            max_date = Some(match max_date {
                Some(m) if m > date => m,
                _ => date,
            });
        }
    }

    if !has_missing {
        return Ok(());
    }

    let min_date = min_date.unwrap();
    let max_date = max_date.unwrap();
    let symbols_str: Vec<&str> = symbols.iter().map(|s| s.as_str()).collect();
    let url = format!(
        "{}/{}..{}?base=EUR&symbols={}",
        FRANKFURTER_BASE, min_date, max_date, symbols_str.join(",")
    );

    eprintln!("Fetching FX rates ({} → {})...", min_date, max_date);

    let resp: FrankfurterTimeSeries = reqwest::get(&url)
        .await
        .context("Failed to bulk-fetch rates")?
        .error_for_status()
        .context("Frankfurter API error")?
        .json()
        .await
        .context("Failed to parse response")?;

    for (date, rates) in &resp.rates {
        for (currency, rate) in rates {
            conn.execute(
                "INSERT OR REPLACE INTO fx_rates (date, base, quote, rate) VALUES (?1, ?2, ?3, ?4)",
                turso::params![date.clone(), "EUR".to_string(), currency.clone(), *rate],
            )
            .await?;
        }
    }

    Ok(())
}

/// Load all FX rates into memory as a sorted vec for fast lookups.
pub async fn load_all_rates(conn: &Connection) -> Result<RateCache> {
    let mut rows = conn
        .query("SELECT date, base, quote, rate FROM fx_rates ORDER BY date", ())
        .await?;

    let mut rates: Vec<(String, String, String, f64)> = Vec::new();
    while let Some(row) = rows.next().await? {
        rates.push((
            row.get::<String>(0)?,
            row.get::<String>(1)?,
            row.get::<String>(2)?,
            row.get::<f64>(3)?,
        ));
    }

    Ok(RateCache { rates })
}

pub struct RateCache {
    // Sorted by date. Each entry: (date, base, quote, rate)
    rates: Vec<(String, String, String, f64)>,
}

impl RateCache {
    /// Lookup rate for base/quote on or before date.
    fn lookup(&self, base: &str, quote: &str, date: &str) -> Option<f64> {
        // Walk backwards from the end to find the most recent rate <= date
        self.rates
            .iter()
            .rev()
            .find(|(d, b, q, _)| d.as_str() <= date && b == base && q == quote)
            .map(|(_, _, _, r)| *r)
    }

    /// Get conversion rate using direct, inverse, or EUR cross-rate.
    pub fn get_rate(&self, from: &str, to: &str, date: &str) -> Option<f64> {
        if from == to {
            return Some(1.0);
        }

        // Direct
        if let Some(r) = self.lookup(from, to, date) {
            return Some(r);
        }
        // Inverse
        if let Some(r) = self.lookup(to, from, date) {
            return Some(1.0 / r);
        }
        // Cross through EUR
        if from != "EUR"
            && to != "EUR"
            && let (Some(f), Some(t)) = (self.lookup("EUR", from, date), self.lookup("EUR", to, date))
        {
            return Some(t / f);
        }
        None
    }
}

#[derive(serde::Deserialize)]
struct FrankfurterTimeSeries {
    #[allow(dead_code)]
    base: String,
    rates: HashMap<String, HashMap<String, f64>>,
}
