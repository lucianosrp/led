//! The rates this computer has, and which ones to ask for.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use led_core::day::{secs_of, shift, today};
use led_core::rates::{Frankfurter, Source};

use crate::expense::Expense;
use crate::ledger::Ledger;

/// Weekends and holidays take the rate of the day before; no holiday is longer.
const OLDEST: i64 = 7;

pub struct Rates {
    /// currency -> day -> how much of it a euro bought
    eur: BTreeMap<String, BTreeMap<String, f64>>,
    today: String,
}

/// One request: from, to, and the currencies.
type Gap = (String, String, BTreeSet<String>);

/// The day itself, or the Friday before a weekend.
fn weekday(day: &str) -> String {
    match (secs_of(day).div_euclid(86_400) + 4).rem_euclid(7) {
        0 => shift(day, -2),
        6 => shift(day, -1),
        _ => day.to_string(),
    }
}

impl Rates {
    /// The latest rate on or before the day, unless it is too old to count.
    fn euro(&self, ccy: &str, day: &str) -> Option<(&str, f64)> {
        let day = day.min(&self.today);
        let (at, rate) = self.eur.get(ccy)?.range(..=day.to_string()).next_back()?;
        (*at >= shift(day, -OLDEST)).then_some((at, *rate))
    }

    /// How many `to` one `from` bought that day.
    pub fn rate(&self, from: &str, to: &str, day: &str) -> Option<f64> {
        let euro = |c: &str| if c == "EUR" { Some(1.0) } else { self.euro(c, day).map(|r| r.1) };
        Some(euro(to)? / euro(from)?).filter(|r| r.is_finite() && *r > 0.0)
    }

    /// Whether this is that day's own rate, as far as anyone can know: the last
    /// weekday's, or an older one when the days around it were asked for already.
    fn has(&self, ccy: &str, day: &str) -> bool {
        let day = day.min(&self.today);
        let later = || self.eur.get(ccy).is_some_and(|r| r.range(day.to_string()..).next().is_some());
        ccy == "EUR" || self.euro(ccy, day).is_some_and(|(at, _)| at >= weekday(day).as_str() || later())
    }

    /// What is missing to put these (currency, day) into `to`.
    fn gap(&self, needed: &[(&str, &str)], to: &str) -> Option<Gap> {
        let missing: Vec<(&str, &str)> = needed
            .iter()
            .flat_map(|(c, d)| [(*c, *d), (to, *d)])
            .map(|(c, d)| (c, d.min(self.today.as_str())))
            .filter(|(c, d)| !self.has(c, d))
            .collect();
        let first = missing.iter().map(|x| x.1).min()?;
        let last = missing.iter().map(|x| x.1).max()?;
        // the rest of a pair may be missing for other days: ask for all of them at once
        Some((shift(first, -OLDEST), last.into(), missing.iter().map(|x| x.0.to_string()).collect()))
    }
}

/// The rates to put these expenses into `to`, asking for those not here yet.
/// Without a connection, what is here has to do.
pub async fn load(ledger: &Ledger, expenses: &[Expense], to: &str) -> Result<Rates> {
    let mut rates = Rates { eur: ledger.rates().await?, today: today() };
    let needed: Vec<(&str, &str)> = expenses.iter().filter(|e| e.currency != to).map(|e| (e.currency.as_str(), e.day())).collect();
    if let Some((from, until, ccys)) = rates.gap(&needed, to) {
        eprintln!("Fetching rates ({from} → {until})...");
        match Frankfurter::default().span(&from, &until, &ccys) {
            Ok(days) => {
                ledger.add_rates(&days).await?;
                rates.eur = ledger.rates().await?;
            }
            Err(e) => eprintln!("No new rates: {e:#}"),
        }
    }
    Ok(rates)
}

/// `led fx pull EURUSD 2021-now`
pub async fn pull(ledger: &Ledger, pair: &str, range: &str) -> Result<()> {
    let pair = pair.to_uppercase();
    let (Some(a), Some(b)) = (pair.get(..3), pair.get(3..)) else { anyhow::bail!("'{pair}' isn't a pair, like EURUSD") };
    if !led_core::is_ccy(a) || !led_core::is_ccy(b) {
        anyhow::bail!("'{pair}' isn't a pair, like EURUSD");
    }
    let (from, until) = years(range, &today())?;
    println!("Fetching {a} and {b} from {from} to {until}...");
    let days = Frankfurter::default().span(&from, &until, &[a.to_string(), b.to_string()].into())?;
    println!("Stored {} daily rates.", ledger.add_rates(&days).await?);
    Ok(())
}

/// "2021", "2021-2023" or "2021-now" as its first and last day.
fn years(range: &str, today: &str) -> Result<(String, String)> {
    let (from, to) = range.split_once('-').unwrap_or((range, range));
    let year = |y: &str| y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit());
    if !year(from) || !(year(to) || to == "now") || (to != "now" && to < from) {
        anyhow::bail!("'{range}' isn't a range: 2021, 2021-2023 or 2021-now");
    }
    let end = if to == "now" { today.to_string() } else { format!("{to}-12-31") };
    Ok((format!("{from}-01-01"), end.min(today.to_string())))
}

pub async fn status(ledger: &Ledger) -> Result<()> {
    let rates = ledger.rates().await?;
    if rates.is_empty() {
        println!("No rates yet. They are fetched when a balance needs them.");
    } else {
        println!("{:<10} {:>6}  Range", "Rates", "Days");
        for (ccy, days) in &rates {
            if let (Some((first, _)), Some((last, _))) = (days.first_key_value(), days.last_key_value()) {
                println!("{:<10} {:>6}  {first} → {last}", format!("EUR/{ccy}"), days.len());
            }
        }
    }
    println!("\nLedger: {} ({} KB)", ledger.file.display(), ledger.size().div_ceil(1024));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rates(rows: &[(&str, &str, f64)], today: &str) -> Rates {
        let mut eur: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
        for (c, d, r) in rows {
            eur.entry(c.to_string()).or_default().insert(d.to_string(), *r);
        }
        Rates { eur, today: today.into() }
    }

    #[test]
    fn a_rate_of_another_year_is_never_used() {
        let r = rates(&[("USD", "2021-12-31", 1.13), ("USD", "2026-01-02", 1.17)], "2026-06-01");
        assert_eq!(r.rate("EUR", "USD", "2021-12-31"), Some(1.13));
        assert_eq!(r.rate("EUR", "USD", "2022-01-03"), Some(1.13), "a long weekend");
        assert_eq!(r.rate("EUR", "USD", "2024-05-05"), None);
        assert_eq!(r.rate("USD", "USD", "2024-05-05"), None);
        assert_eq!(r.gap(&[("EUR", "2024-05-05")], "USD"), Some(("2024-04-28".into(), "2024-05-05".into(), ["USD".to_string()].into())));
    }

    #[test]
    fn weekends_and_holidays_are_asked_for_once() {
        // Fri 2 Jan, Tue 6 Jan; Mon 5 Jan was a holiday
        let r = rates(
            &[("USD", "2026-01-02", 1.17), ("USD", "2026-01-06", 1.18), ("HKD", "2026-01-02", 9.0), ("HKD", "2026-01-06", 9.1)],
            "2026-01-07",
        );
        assert_eq!(r.gap(&[("USD", "2026-01-02"), ("USD", "2026-01-04"), ("USD", "2026-01-05")], "HKD"), None);
        assert_eq!(r.rate("USD", "HKD", "2026-01-04"), Some(9.0 / 1.17));
        // Wednesday's isn't out yet: ask, and use Tuesday's until it is
        assert!(r.gap(&[("USD", "2026-01-07")], "HKD").is_some());
        assert_eq!(r.rate("USD", "HKD", "2026-01-07"), Some(9.1 / 1.18));
        assert_eq!(r.rate("USD", "HKD", "2027-01-01"), Some(9.1 / 1.18), "a day to come takes today's");
    }

    #[test]
    fn ranges() {
        let y = |s: &str| years(s, "2026-06-01").ok();
        assert_eq!(y("2021"), Some(("2021-01-01".into(), "2021-12-31".into())));
        assert_eq!(y("2021-2023"), Some(("2021-01-01".into(), "2023-12-31".into())));
        assert_eq!(y("2021-now"), Some(("2021-01-01".into(), "2026-06-01".into())));
        assert_eq!(y("2026").unwrap().1, "2026-06-01");
        for no in ["21", "2023-2021", "now", "2021-x", ""] {
            assert_eq!(y(no), None, "{no}");
        }
    }
}
