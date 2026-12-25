//! Taking a Tricount's entries into the ledger, and writing the ledger's into
//! a Tricount. What both have already is left alone, so either can be repeated.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use led_core::money::{digits, text};
use led_core::random::uuid;
use led_core::tricount::{Book, Kind, Line, Source, Tricount, book};
use serde_json::{Value, json};

use crate::expense::{Expense, Participant, Share};

/// One entry there: its number, and what it is here.
pub struct Entry {
    pub id: i64,
    pub expenses: Vec<Expense>,
}

pub struct Remote {
    pub title: String,
    pub currency: String,
    /// name here -> id there
    members: BTreeMap<String, String>,
    pub entries: Vec<Entry>,
}

/// Names are lowercase here.
fn local(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn key(link: &str) -> Result<String> {
    led_core::tricount::key(link).context("that isn't a Tricount link, like https://tricount.com/tAbc123Def456")
}

/// What an entry says, as expenses: who paid for whom.
fn expenses(line: &Line, name: impl Fn(&str) -> String) -> Vec<Expense> {
    let ccy = &line.total_currency;
    let unit = 10f64.powi(digits(ccy) as i32);
    let title = line.title.split_whitespace().collect::<Vec<_>>().join(" ");
    let one = |payer: String, participants: Vec<Participant>, total: i64| Expense {
        id: 0,
        payer,
        participants,
        amount: total as f64 / unit,
        currency: ccy.clone(),
        label: match (title.as_str(), line.kind) {
            ("", Kind::Payment) => "payment".into(),
            ("", _) => "expense".into(),
            (t, _) => t.into(),
        },
        at: format!("{} 00:00", line.date),
    };
    let by = name(&line.by);
    let others = line.parts.iter().filter(|p| p.who != line.by && p.total > 0);
    if line.kind == Kind::Income {
        // whoever got the money owes the others their part of it
        let to = |other: String, v| {
            let who = vec![
                Participant { name: other.clone(), share: Share::Equal },
                Participant { name: by.clone(), share: Share::Fixed(v as f64 / unit) },
            ];
            one(other, who, v)
        };
        return others.map(|p| to(name(&p.who), p.total)).collect();
    }
    let mut who = vec![Participant { name: by.clone(), share: Share::Equal }];
    who.extend(others.map(|p| Participant { name: name(&p.who), share: Share::Fixed(p.total as f64 / unit) }));
    vec![one(by, who, line.total)]
}

/// Tricount's JSON for one group.
fn remote(registry: &Value) -> Result<Remote> {
    let Book { title, currency, people, lines } = book(&json!({"Response": [{"Registry": registry}]}))?;
    let mut members = BTreeMap::new();
    for m in registry["memberships"].as_array().into_iter().flatten().map(|m| &m["RegistryMembershipNonUser"]) {
        if let (Some(id), Some(n)) = (m["uuid"].as_str(), m["alias"]["display_name"].as_str())
            && members.insert(local(n), id.to_string()).is_some()
        {
            bail!("two people are called {n} in \"{title}\"");
        }
    }
    let names: BTreeMap<&str, String> = people.iter().map(|(id, n)| (id.as_str(), local(n))).collect();
    let numbers: BTreeMap<String, i64> = registry["all_registry_entry"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| &e["RegistryEntry"])
        .filter_map(|e| Some((format!("t{}", e["uuid"].as_str()?.replace('-', "")), e["id"].as_i64()?)))
        .collect();
    let name = |id: &str| names.get(id).cloned().unwrap_or_else(|| "someone".into());
    let mut lines = lines;
    lines.sort_by(|a, b| (&a.date, a.at).cmp(&(&b.date, b.at)));
    let entries = lines.iter().map(|l| Entry { id: numbers.get(&l.id).copied().unwrap_or(0), expenses: expenses(l, name) }).collect();
    Ok(Remote { title, currency, members, entries })
}

pub fn read(tricount: &impl Source, link: &str) -> Result<Remote> {
    let v = tricount.read(&key(link)?)?;
    remote(v["Response"].as_array().and_then(|a| a.iter().find_map(|x| x.get("Registry"))).context("no Tricount in the answer")?)
}

/// The same expense, whoever wrote it: day, what for, who paid how much for whom.
fn same(e: &Expense) -> (String, String, String, Vec<(String, i64)>) {
    let mut parts: Vec<(String, i64)> = e.parts().into_iter().filter(|p| p.1 != 0).map(|(n, v)| (n.to_string(), v)).collect();
    parts.sort();
    (e.day().to_string(), local(&e.label), format!("{} {}", e.payer, e.currency), parts)
}

/// Those that `there` doesn't have yet. Two equal ones need two over there.
pub fn missing<'a>(from: impl IntoIterator<Item = &'a Expense>, there: impl IntoIterator<Item = &'a Expense>) -> Vec<&'a Expense> {
    let mut have: BTreeMap<_, usize> = BTreeMap::new();
    for e in there {
        *have.entry(same(e)).or_default() += 1;
    }
    let mut new = |e: &&Expense| match have.get_mut(&same(e)) {
        Some(n) if *n > 0 => {
            *n -= 1;
            false
        }
        _ => true,
    };
    from.into_iter().filter(|e| new(e)).collect()
}

impl Remote {
    pub fn expenses(&self) -> impl Iterator<Item = &Expense> {
        self.entries.iter().flat_map(|e| &e.expenses)
    }

    /// What Tricount wants for a new entry.
    pub fn payload(&self, e: &Expense) -> Result<Value> {
        if e.currency != self.currency {
            bail!("it is in {}, and this Tricount in {}", e.currency, self.currency);
        }
        let member = |name: &str| {
            let there = || self.members.keys().cloned().collect::<Vec<_>>().join(", ");
            self.members.get(name).with_context(|| format!("{name} isn't in this Tricount ({})", there()))
        };
        // money that left someone's pocket is negative there
        let cash = |v: i64| json!({"value": format!("-{}", text(v, &e.currency)), "currency": e.currency});
        let parts =
            e.parts().into_iter().map(|(name, v)| Ok(json!({"membership_uuid": member(name)?, "amount": cash(v), "type": "AMOUNT"})));
        let seconds = if e.at.len() == 16 { ":00" } else { "" };
        Ok(json!({
            "uuid": uuid(),
            "description": e.label,
            "amount": cash(e.total()),
            "membership_uuid_owner": member(&e.payer)?,
            "allocations": parts.collect::<Result<Vec<_>>>()?,
            "type_transaction": "NORMAL",
            "status": "ACTIVE",
            "date": format!("{}{seconds}.000000", e.at),
        }))
    }
}

/// Only someone who joined may write; reading alone doesn't join.
fn join(tricount: &Tricount, link: &str) -> Result<i64> {
    let key = key(link)?;
    let ask = json!({"all_registry_active": [{"public_identifier_token": key}], "all_registry_archived": [], "all_registry_deleted": []});
    let v = tricount.call("POST", "registry-synchronization", Some(&ask))?;
    let groups = v["Response"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["RegistrySynchronization"]["all_registry_active"].as_array())
        .flatten();
    groups.filter(|g| g["public_identifier_token"] == key).find_map(|g| g["id"].as_i64()).context("Tricount didn't let us join")
}

/// Write these, one entry each. Says how each one went; gives how many did.
pub fn push(tricount: &Tricount, link: &str, new: &[(&Expense, Value)]) -> Result<usize> {
    let group = join(tricount, link)?;
    let mut done = 0;
    for (e, payload) in new {
        match tricount.call("POST", &format!("registry/{group}/registry-entry"), Some(payload)) {
            Ok(_) => {
                done += 1;
                println!("  ✓ [{}] {}", e.id, e.headline());
            }
            Err(why) => println!("  ✗ [{}] {}: {why:#}", e.id, e.headline()),
        }
    }
    Ok(done)
}

pub fn remove(tricount: &Tricount, link: &str, entry: i64) -> Result<()> {
    let group = join(tricount, link)?;
    tricount.call("DELETE", &format!("registry/{group}/registry-entry/{entry}"), None).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::balance::debts;
    use crate::expense::tests::parse;
    use led_core::fixtures::{entry, registry};

    fn flat() -> Remote {
        let gbp = |v| (v, "GBP");
        let mut all = vec![
            entry(
                1,
                "NORMAL",
                "Ann",
                gbp("-100.01"),
                ("-900.10", "HKD"),
                &[("Ann", "-50.01", "-450.10", Some(1)), ("Bo", "-50.00", "-450.00", Some(1))],
                "a",
            ),
            entry(2, "BALANCE", "Bo", gbp("-20.00"), gbp("-20.00"), &[("Ann", "-20.00", "-20.00", None)], "a"),
            entry(3, "INCOME", "Ann", gbp("10.00"), gbp("10.00"), &[("Ann", "5.00", "5.00", None), ("Bo", "5.00", "5.00", None)], "a"),
        ];
        for (i, e) in all.iter_mut().enumerate() {
            e["RegistryEntry"]["id"] = json!(100 + i);
        }
        read(&move |_: &str| Ok(registry(all.clone())), "https://tricount.com/tAbc123Def456").unwrap()
    }

    #[test]
    fn everything_in_a_tricount_counts() {
        let r = flat();
        assert_eq!((r.title.as_str(), r.entries.len(), r.entries[2].id), ("Flat", 3, 102));
        let all: Vec<Expense> = r.expenses().cloned().collect();
        assert_eq!(
            all.iter().map(Expense::headline).collect::<Vec<_>>(),
            [r#"ann paid 100.01 GBP for "Thing 1""#, r#"bo paid 20.00 GBP for "Thing 2""#, r#"bo paid 5.00 GBP for "Thing 3""#]
        );
        // 50 of the first, less the 20 paid back and half of the 10 that came in
        assert_eq!(debts(&all).iter().map(ToString::to_string).collect::<Vec<_>>(), ["bo owes ann 25.00 GBP"]);
        assert!(read(&|_: &str| bail!("never asked"), "https://evil.example/x").is_err());
    }

    #[test]
    fn what_is_there_already_is_left_alone() {
        let r = flat();
        let mut mine: Vec<Expense> = r.expenses().cloned().collect();
        assert!(missing(r.expenses(), &mine).is_empty());
        mine.remove(0);
        mine.push(parse("ann bo:50 100.01 GBP thing  1 2026-03-01 18:30").unwrap());
        assert!(missing(r.expenses(), &mine).is_empty(), "typed by hand, it is the same one");
        let twice = [mine[0].clone(), mine[0].clone()];
        assert_eq!(missing(&twice, &mine).len(), 1);
    }

    #[test]
    fn an_entry_to_write_adds_up() {
        let r = flat();
        let p = r.payload(&parse("ann bo 10.01 GBP tea 2026-03-05 18:30").unwrap()).unwrap();
        assert_eq!((p["amount"]["value"].as_str(), p["date"].as_str()), (Some("-10.01"), Some("2026-03-05 18:30:00.000000")));
        assert_eq!(p["membership_uuid_owner"], "0000-Ann");
        let of =
            |i: usize| (p["allocations"][i]["membership_uuid"].as_str().unwrap(), p["allocations"][i]["amount"]["value"].as_str().unwrap());
        assert_eq!((of(0), of(1)), (("0000-Ann", "-5.01"), ("0000-Bo", "-5.00")));
        let no = |s: &str| r.payload(&parse(s).unwrap()).unwrap_err().to_string();
        assert_eq!(no("ann cy 5 GBP x"), "cy isn't in this Tricount (ann, bo)");
        assert_eq!(no("ann bo 5 EUR x"), "it is in EUR, and this Tricount in GBP");
    }
}
