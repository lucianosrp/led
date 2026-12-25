//! Who owes whom, in whole units.

use std::collections::BTreeMap;

use anyhow::{Result, anyhow};
use led_core::money::{allocate, convert, settle, text};

use crate::expense::Expense;

#[derive(Debug, PartialEq)]
pub struct Debt {
    pub from: String,
    pub to: String,
    pub amount: i64,
    pub currency: String,
}

impl std::fmt::Display for Debt {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} owes {} {} {}", self.from, self.to, text(self.amount, &self.currency), self.currency)
    }
}

/// What each pair owes each other, per currency.
pub fn debts(expenses: &[Expense]) -> Vec<Debt> {
    // (currency, one, other) -> what `one` owes `other`; the names in order
    let mut pairs: BTreeMap<(&str, &str, &str), i64> = BTreeMap::new();
    for e in expenses {
        for (name, part) in e.parts() {
            let payer = e.payer.as_str();
            if name < payer {
                *pairs.entry((&e.currency, name, payer)).or_default() += part;
            } else if name > payer {
                *pairs.entry((&e.currency, payer, name)).or_default() -= part;
            }
        }
    }
    let owed = pairs.into_iter().filter(|x| x.1 != 0);
    let mut out: Vec<Debt> = owed
        .map(|((ccy, one, other), v)| {
            let (from, to) = if v > 0 { (one, other) } else { (other, one) };
            Debt { from: from.into(), to: to.into(), amount: v.abs(), currency: ccy.into() }
        })
        .collect();
    out.sort_by(|a, b| (&a.from, &a.to).cmp(&(&b.from, &b.to)));
    out
}

/// The same expenses in one currency, each at the rate of its own day.
pub fn in_currency(expenses: &[Expense], to: &str, rate: impl Fn(&Expense) -> Option<f64>) -> Result<Vec<Expense>> {
    use crate::expense::{Participant, Share};
    expenses
        .iter()
        .map(|e| {
            if e.currency == to {
                return Ok(e.clone());
            }
            let rate = rate(e).ok_or_else(|| anyhow!("there is no {} rate for {} on {}", to, e.currency, e.day()))?;
            let total = convert(e.total(), rate, &e.currency, to);
            let (who, parts): (Vec<&str>, Vec<i64>) = e.parts().into_iter().unzip();
            let unit = 10f64.powi(led_core::money::digits(to) as i32);
            let fixed = |(name, v): (&str, i64)| Participant { name: name.into(), share: Share::Fixed(v as f64 / unit) };
            Ok(Expense {
                participants: who.into_iter().zip(allocate(total, &parts)).map(fixed).collect(),
                amount: total as f64 / unit,
                currency: to.into(),
                ..e.clone()
            })
        })
        .collect()
}

/// The fewest payments that settle everything; all in one currency.
pub fn simplify(debts: &[Debt]) -> Vec<Debt> {
    let Some(ccy) = debts.first().map(|d| &d.currency) else { return vec![] };
    let mut net: BTreeMap<String, i64> = BTreeMap::new();
    for d in debts {
        *net.entry(d.from.clone()).or_default() -= d.amount;
        *net.entry(d.to.clone()).or_default() += d.amount;
    }
    settle(&net).into_iter().map(|(from, to, amount)| Debt { from, to, amount, currency: ccy.clone() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expense::tests::parse;

    fn say(d: &[Debt]) -> Vec<String> {
        d.iter().map(ToString::to_string).collect()
    }

    fn all(lines: &[&str]) -> Vec<Expense> {
        lines.iter().map(|l| parse(l).unwrap()).collect()
    }

    #[test]
    fn both_ways_cancel_out_per_currency() {
        let e = all(&["ann bob 100 USD a", "bob ann 30 USD b", "ann bob 1001 JPY c", "bob ann:5 5 EUR d", "ann bob:5 5 EUR e"]);
        assert_eq!(say(&debts(&e)), ["bob owes ann 500 JPY", "bob owes ann 35.00 USD"]);
        assert!(debts(&all(&["ann 5 USD alone"])).is_empty());
    }

    #[test]
    fn thirds_never_drift() {
        let e = all(&["ann bob carol 100 USD x"; 300]);
        assert_eq!(say(&debts(&e)), ["bob owes ann 9999.00 USD", "carol owes ann 9999.00 USD"]);
    }

    #[test]
    fn converted_at_each_day_then_simplified() {
        let e = all(&["ann bob 100 USD a 2026-01-02", "bob carol 1000 JPY b 2026-01-02", "carol ann 80 HKD c 2026-01-03"]);
        let rate = |e: &Expense| match (e.currency.as_str(), e.day()) {
            ("USD", "2026-01-02") => Some(8.0),
            ("JPY", "2026-01-02") => Some(0.05),
            _ => None,
        };
        let d = debts(&in_currency(&e, "HKD", rate).unwrap());
        assert_eq!(say(&d), ["ann owes carol 40.00 HKD", "bob owes ann 400.00 HKD", "carol owes bob 25.00 HKD"]);
        assert_eq!(say(&simplify(&d)), ["bob owes ann 360.00 HKD", "bob owes carol 15.00 HKD"]);
        let e = in_currency(&all(&["ann bob 1 GBP a 2026-01-02"]), "HKD", rate).unwrap_err();
        assert_eq!(e.to_string(), "there is no HKD rate for GBP on 2026-01-02");
    }
}
