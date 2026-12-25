//! The ledger at a glance.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use led_core::money::text;

use crate::balance::debts;
use crate::ledger::Ledger;
use crate::rates;

pub async fn print(ledger: &Ledger) -> Result<()> {
    let all = ledger.all().await?;
    let days = || all.iter().map(|e| e.day());
    let (Some(first), Some(last)) = (days().min(), days().max()) else {
        println!("Nothing here yet. Record an expense: led alice bob 100 USD dinner");
        return Ok(());
    };
    let people: BTreeSet<&str> =
        all.iter().flat_map(|e| e.participants.iter().map(|p| p.name.as_str()).chain([e.payer.as_str()])).collect();
    println!("Expenses: {}", all.len());
    println!("Period:   {first} → {last}");
    println!("People:   {} ({})", people.len(), people.into_iter().collect::<Vec<_>>().join(", "));

    // currency -> payer -> what they paid
    let mut paid: BTreeMap<&str, BTreeMap<&str, i64>> = BTreeMap::new();
    let mut number: BTreeMap<&str, usize> = BTreeMap::new();
    for e in &all {
        *paid.entry(&e.currency).or_default().entry(&e.payer).or_default() += e.total();
        *number.entry(&e.currency).or_default() += 1;
    }
    let mut currencies: Vec<_> = paid.into_iter().collect();
    currencies.sort_by_key(|(c, _)| std::cmp::Reverse(number[c]));
    println!("\nPaid:");
    for (ccy, payers) in currencies {
        println!("  {} {ccy} in {}", text(payers.values().sum(), ccy), crate::count(number[ccy], "expense"));
        let mut payers: Vec<_> = payers.into_iter().collect();
        payers.sort_by_key(|p| std::cmp::Reverse(p.1));
        for (name, v) in payers {
            println!("    {name}: {}", text(v, ccy));
        }
    }

    println!("\nBalances:");
    let owed = debts(&all);
    for d in &owed {
        println!("  {d}");
    }
    if owed.is_empty() {
        println!("  All settled up!");
    }
    println!();
    rates::status(ledger).await
}
