//! An expense as it is typed, kept and split.

use std::collections::HashMap;

use anyhow::{Result, bail};
use led_core::day::is_day;
use led_core::is_ccy;
use led_core::money::{allocate, digits, text};
use serde::{Deserialize, Serialize};

/// Short names: one person, or a whole group.
pub type Aliases = HashMap<String, Vec<String>>;

/// How much of an expense is someone's.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum Share {
    /// the same as the others who have no share of their own
    Equal,
    /// of the whole amount: `bob:50%`
    Percent(f64),
    /// in the expense's currency: `bob:10`
    Fixed(f64),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Participant {
    pub name: String,
    pub share: Share,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expense {
    /// 0 until it is in the ledger
    pub id: i64,
    pub payer: String,
    /// the payer is always one of them
    pub participants: Vec<Participant>,
    pub amount: f64,
    pub currency: String,
    pub label: String,
    /// "2026-06-01 10:00", local time; empty: when it is recorded
    pub at: String,
}

/// An amount in the currency's smallest unit (cents, yen).
fn minor(v: f64, ccy: &str) -> i64 {
    (v * 10f64.powi(digits(ccy) as i32)).round() as i64
}

/// A plain number: "nan" and "inf" are names here.
fn number(s: &str) -> Option<f64> {
    let digits_first = s.trim_start_matches(['-', '+', '.']).starts_with(|c: char| c.is_ascii_digit());
    s.parse::<f64>().ok().filter(|v| digits_first && v.is_finite())
}

/// Refuses 12.345 dollars and half a yen, which nobody can owe.
fn amount(s: &str, ccy: &str) -> Result<f64> {
    let Some(v) = number(s) else { bail!("'{s}' isn't an amount") };
    if v < 0.0 {
        bail!("an amount can't be negative: {s}");
    }
    if v > 1e11 {
        bail!("{s} is too much");
    }
    let scaled = v * 10f64.powi(digits(ccy) as i32);
    if (scaled - scaled.round()).abs() > 1e-6 + scaled * 1e-14 {
        bail!("{ccy} has {} decimals, so {s} can't be paid", digits(ccy));
    }
    Ok(v)
}

fn is_time(s: &str) -> bool {
    let n = |r: std::ops::Range<usize>| s.get(r).filter(|x| x.bytes().all(|b| b.is_ascii_digit())).and_then(|x| x.parse::<u32>().ok());
    s.len() == 5 && s.as_bytes()[2] == b':' && n(0..2).is_some_and(|h| h < 24) && n(3..5).is_some_and(|m| m < 60)
}

/// `dinner`, `dinner 2026-06-01` or `dinner 2026-06-01 10:00`.
fn label_and_time(tail: &[String]) -> Result<(String, String)> {
    let (label, at) = match tail {
        [label @ .., day, time] if !label.is_empty() && is_day(day) && is_time(time) => (label, format!("{day} {time}")),
        [label @ .., day] if !label.is_empty() && is_day(day) => (label, format!("{day} 00:00")),
        all => (all, String::new()),
    };
    // one line, or `export` couldn't write it as one
    let label = label.join(" ").replace(char::is_control, " ").trim().to_string();
    if label.is_empty() {
        bail!("say what it was for");
    }
    Ok((label, at))
}

/// `bob`, `bob:50%` or `bob:10`; an alias stands for everyone in it.
fn participants(arg: &str, ccy: &str, aliases: &Aliases) -> Result<Vec<Participant>> {
    let (name, share) = match arg.rsplit_once(':') {
        None => (arg, Share::Equal),
        Some((name, share)) => match share.strip_suffix('%') {
            Some(p) => match number(p) {
                Some(p) if (0.0..=100.0).contains(&p) => (name, Share::Percent(p)),
                _ => bail!("'{arg}': a percentage is from 0 to 100"),
            },
            None => (name, Share::Fixed(amount(share, ccy)?)),
        },
    };
    let name = name.to_lowercase();
    if name.is_empty() {
        bail!("'{arg}' has no name");
    }
    let names = aliases.get(&name).cloned().unwrap_or_else(|| vec![name]);
    Ok(names.into_iter().map(|name| Participant { name, share }).collect())
}

impl Expense {
    /// `<payer> [participants...] <amount> <currency> <label> [date] [time]`
    pub fn parse(args: &[String], aliases: &Aliases) -> Result<Self> {
        let Some(i) = args.iter().position(|a| number(a).is_some()) else { bail!("there is no amount in it") };
        if i == 0 {
            bail!("the payer comes first, then the amount");
        }
        let [paid, ccy, tail @ ..] = &args[i..] else { bail!("after the amount come its currency and what it was for") };
        let currency = ccy.to_uppercase();
        if !is_ccy(&currency) {
            bail!("'{ccy}' isn't a currency, like USD");
        }
        let paid = amount(paid, &currency)?;
        if paid == 0.0 {
            bail!("the amount is zero");
        }
        let (label, at) = label_and_time(tail)?;

        let mut who: Vec<Participant> = Vec::new();
        let named = args[..i].iter().map(|a| participants(a, &currency, aliases)).collect::<Result<Vec<_>>>()?;
        for p in named.into_iter().flatten() {
            match who.iter_mut().find(|w| w.name == p.name) {
                None => who.push(p),
                // someone in a group's alias may have a share of their own
                Some(w) if w.share == Share::Equal => w.share = p.share,
                Some(w) if p.share == Share::Equal || w.share == p.share => {}
                Some(_) => bail!("{} has two different shares", p.name),
            }
        }
        let e = Expense { id: 0, payer: who[0].name.clone(), participants: who, amount: paid, currency, label, at };
        let given: i64 = e.given().iter().sum();
        if given > e.total() {
            bail!("the shares come to {}, more than {} {}", e.text(given), e.text(e.total()), e.currency);
        }
        Ok(e)
    }

    /// The amount in the currency's smallest unit.
    pub fn total(&self) -> i64 {
        minor(self.amount, &self.currency)
    }

    pub fn text(&self, minor: i64) -> String {
        text(minor, &self.currency)
    }

    /// The shares that were said, in the order of the participants; 0 for `Equal`.
    fn given(&self) -> Vec<i64> {
        self.participants
            .iter()
            .map(|p| match p.share {
                Share::Equal => 0,
                Share::Percent(p) => (self.total() as f64 * p / 100.0).round() as i64,
                Share::Fixed(v) => minor(v, &self.currency),
            })
            .collect()
    }

    /// Everyone's part, in whole units; always adds up to the total. What is
    /// left after the shares that were said is split equally among the others,
    /// and the payer bears what nobody else does.
    pub fn parts(&self) -> Vec<(&str, i64)> {
        let mut parts = self.given();
        let left = self.total() - parts.iter().sum::<i64>();
        let equal: Vec<i64> = self.participants.iter().map(|p| i64::from(p.share == Share::Equal)).collect();
        if equal.contains(&1) {
            for (p, more) in parts.iter_mut().zip(allocate(left.max(0), &equal)) {
                *p += more;
            }
        } else if let Some(i) = self.participants.iter().position(|p| p.name == self.payer) {
            parts[i] += left;
        }
        self.participants.iter().map(|p| p.name.as_str()).zip(parts).collect()
    }

    pub fn has(&self, name: &str) -> bool {
        self.payer == name || self.participants.iter().any(|p| p.name == name)
    }

    pub fn day(&self) -> &str {
        self.at.get(..10).unwrap_or(&self.at)
    }

    /// `alice paid 100.00 USD for "dinner"`
    pub fn headline(&self) -> String {
        format!("{} paid {} {} for \"{}\"", self.payer, self.text(self.total()), self.currency, self.label)
    }

    /// The headline, and who bears what.
    pub fn summary(&self) -> String {
        let when = if self.at.is_empty() { String::new() } else { format!(" on {}", self.at) };
        let mut out = format!("{}{when}\nSplit:", self.headline());
        for ((name, part), p) in self.parts().into_iter().zip(&self.participants) {
            let how = match p.share {
                Share::Equal => String::new(),
                Share::Percent(p) => format!(" ({p}%)"),
                Share::Fixed(_) => " (fixed)".into(),
            };
            let owes = if name == self.payer { " (payer)".to_string() } else { format!(" → owes {}", self.payer) };
            out += &format!("\n  {name}: {} {}{how}{owes}", self.text(part), self.currency);
        }
        out
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn parse(s: &str) -> Result<Expense> {
        let aliases = [("b".to_string(), vec!["bob".to_string()]), ("friends".into(), vec!["bob".into(), "carol".into()])].into();
        Expense::parse(&crate::files::words(s), &aliases)
    }

    fn parts(s: &str) -> String {
        parse(s).unwrap().parts().iter().map(|(n, v)| format!("{n} {v}")).collect::<Vec<_>>().join(", ")
    }

    #[test]
    fn every_split_adds_up() {
        assert_eq!(parts("alice bob 100 USD dinner"), "alice 5000, bob 5000");
        assert_eq!(parts("alice bob carol 100 USD trip"), "alice 3334, bob 3333, carol 3333");
        assert_eq!(parts("alice bob carol 1000 JPY trip"), "alice 334, bob 333, carol 333");
        assert_eq!(parts("alice bob:70% 100 USD lunch"), "alice 3000, bob 7000");
        assert_eq!(parts("alice bob:80 100 USD dinner"), "alice 2000, bob 8000");
        assert_eq!(parts("alice bob:60 carol 100 USD trip"), "alice 2000, bob 6000, carol 2000");
        assert_eq!(parts("alice bob:50% carol 300 USD trip"), "alice 7500, bob 15000, carol 7500");
        assert_eq!(parts("alice bob:0 100 USD gift"), "alice 10000, bob 0");
        assert_eq!(parts("alice bob:100 100 USD gift"), "alice 0, bob 10000");
        assert_eq!(parts("alice:20% bob:30% 100 USD x"), "alice 7000, bob 3000", "the payer bears what nobody else does");
        assert_eq!(parts("alice 9.99 USD lunch"), "alice 999");
    }

    #[test]
    fn labels_and_times() {
        let of = |s: &str| parse(s).map(|e| (e.label, e.at)).unwrap();
        assert_eq!(of("alice bob 50 EUR fancy dinner"), ("fancy dinner".into(), String::new()));
        assert_eq!(of("alice bob 50 eur dinner 2026-06-01"), ("dinner".into(), "2026-06-01 00:00".into()));
        assert_eq!(of("alice bob 50 EUR fancy dinner 2026-01-15 18:30"), ("fancy dinner".into(), "2026-01-15 18:30".into()));
        assert_eq!(of("alice bob 50 EUR 2026-01-15"), ("2026-01-15".into(), String::new()), "a label may be a date");
        assert_eq!(of("alice bob 50 EUR dinner 2026-02-31").0, "dinner 2026-02-31", "there is no such day");
    }

    #[test]
    fn aliases_are_people_and_never_words_of_the_label() {
        assert_eq!(parts("alice b:20% 10 USD b"), "alice 800, bob 200");
        assert_eq!(parse("alice b 10 USD b").unwrap().label, "b");
        assert_eq!(parts("alice friends 30 USD x"), "alice 1000, bob 1000, carol 1000");
        assert_eq!(parts("alice friends b:0 30 USD x"), "alice 1500, bob 0, carol 1500", "one of them can have their own share");
        assert_eq!(parts("bob friends 30 USD x"), "bob 1500, carol 1500", "nobody counts twice");
        assert_eq!(parse("friends 30 USD x").unwrap().payer, "bob");
    }

    #[test]
    fn what_is_refused() {
        for (s, why) in [
            ("alice bob dinner", "no amount"),
            ("100 USD dinner", "payer comes first"),
            ("alice bob 100", "after the amount"),
            ("alice bob 100 USD", "what it was for"),
            ("alice bob 100 dinner tonight", "isn't a currency"),
            ("alice bob 0 USD x", "zero"),
            ("alice bob -5 USD x", "negative"),
            ("alice bob 10.005 USD x", "2 decimals"),
            ("alice bob 10.5 JPY x", "0 decimals"),
            ("alice bob:60% carol:50% 100 USD x", "more than"),
            ("alice bob:60 carol:50% 100 USD x", "more than"),
            ("alice bob:80 carol:30 100 USD x", "more than"),
            ("alice bob:-5 100 USD x", "negative"),
            ("alice bob:x 100 USD x", "isn't an amount"),
            ("alice :5 100 USD x", "no name"),
            ("alice bob:1 bob:2 100 USD x", "two different"),
        ] {
            let e = parse(s).expect_err(s).to_string();
            assert!(e.contains(why), "{s}: {e}");
        }
        assert_eq!(parse("nan inf 0.29 EUR tea").unwrap().total(), 29, "nan is somebody's grandmother");
    }
}
