use std::collections::HashMap;

use anyhow::Result;
use turso::Connection;

use crate::db::{self, ExpenseRow};
use crate::expense::{Participant, ShareMode};
use crate::fx;

/// Compute per-participant shares for a single expense row.
fn compute_shares(row: &ExpenseRow) -> Result<Vec<(String, f64)>> {
    let participants: Vec<Participant> = serde_json::from_str(&row.participants_json)?;

    let total_fixed: f64 = participants
        .iter()
        .filter_map(|p| match p.share {
            ShareMode::Fixed(amt) => Some(amt),
            _ => None,
        })
        .sum();

    let total_pct: f64 = participants
        .iter()
        .filter_map(|p| match p.share {
            ShareMode::Percent(pct) => Some(pct),
            _ => None,
        })
        .sum();

    let pct_amount = row.amount * total_pct / 100.0;
    let remainder = row.amount - total_fixed - pct_amount;

    let equal_count = participants
        .iter()
        .filter(|p| p.share == ShareMode::Equal)
        .count();

    let equal_share = if equal_count > 0 && remainder > 0.0 {
        remainder / equal_count as f64
    } else {
        0.0
    };

    let mut shares = Vec::new();
    for p in &participants {
        if p.name == row.payer {
            continue;
        }
        let share = match p.share {
            ShareMode::Fixed(amt) => amt,
            ShareMode::Percent(pct) => row.amount * pct / 100.0,
            ShareMode::Equal => equal_share,
        };
        if share > 0.0 {
            shares.push((p.name.clone(), share));
        }
    }
    Ok(shares)
}

/// Net out bidirectional debts.
fn net_out<K: std::hash::Hash + Eq + Clone + Ord>(
    debts: &HashMap<(K, K), f64>,
) -> Vec<(K, K, f64)> {
    let mut result = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for ((debtor, creditor), amount) in debts {
        let pair_key = if debtor < creditor {
            (debtor.clone(), creditor.clone())
        } else {
            (creditor.clone(), debtor.clone())
        };
        if seen.contains(&pair_key) {
            continue;
        }
        seen.insert(pair_key);

        let reverse = debts
            .get(&(creditor.clone(), debtor.clone()))
            .copied()
            .unwrap_or(0.0);

        let net = amount - reverse;
        if net.abs() < 0.01 {
            continue;
        }
        if net > 0.0 {
            result.push((debtor.clone(), creditor.clone(), net));
        } else {
            result.push((creditor.clone(), debtor.clone(), -net));
        }
    }

    result
}

/// Compute balances, optionally converting everything to a target currency.
pub async fn compute_balances(
    conn: &Connection,
    target_currency: Option<&str>,
) -> Result<Vec<(String, String, f64, String)>> {
    let rows = db::list_expenses(conn).await?;

    match target_currency {
        None => {
            // Per-currency balances
            let mut debts: HashMap<(String, String, String), f64> = HashMap::new();
            for row in &rows {
                for (name, share) in compute_shares(row)? {
                    let key = (name, row.payer.clone(), row.currency.clone());
                    *debts.entry(key).or_default() += share;
                }
            }

            // Net out per (debtor, creditor, currency)
            let mut result = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for ((debtor, creditor, currency), amount) in &debts {
                let pair_key = if debtor < creditor {
                    (debtor.clone(), creditor.clone(), currency.clone())
                } else {
                    (creditor.clone(), debtor.clone(), currency.clone())
                };
                if seen.contains(&pair_key) {
                    continue;
                }
                seen.insert(pair_key);

                let reverse = debts
                    .get(&(creditor.clone(), debtor.clone(), currency.clone()))
                    .copied()
                    .unwrap_or(0.0);
                let net = amount - reverse;
                if net.abs() < 0.01 {
                    continue;
                }
                if net > 0.0 {
                    result.push((debtor.clone(), creditor.clone(), net, currency.clone()));
                } else {
                    result.push((creditor.clone(), debtor.clone(), -net, currency.clone()));
                }
            }
            result.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            Ok(result)
        }
        Some(tc) => {
            let target = tc.to_uppercase();

            // Load cached rates and bulk pre-fetch any missing
            let rate_cache = fx::load_all_rates(conn).await?;
            let needed: Vec<(String, String)> = rows
                .iter()
                .filter(|r| r.currency != target)
                .map(|r| (r.currency.clone(), r.created_at.clone()))
                .collect();
            fx::ensure_rates(conn, &rate_cache, &target, &needed).await?;
            let rate_cache = fx::load_all_rates(conn).await?;

            let mut debts: HashMap<(String, String), f64> = HashMap::new();
            for row in &rows {
                let rate = if row.currency == target {
                    1.0
                } else {
                    let date = &row.created_at[..10];
                    rate_cache.get_rate(&row.currency, &target, date).ok_or_else(|| {
                        anyhow::anyhow!(
                            "No FX rate for {}/{} on {}. Run: led fx pull EUR{} {}",
                            row.currency, target, date, row.currency, &date[..4]
                        )
                    })?
                };

                for (name, share) in compute_shares(row)? {
                    let key = (name, row.payer.clone());
                    *debts.entry(key).or_default() += share * rate;
                }
            }

            let netted = net_out(&debts);
            let mut result: Vec<(String, String, f64, String)> = netted
                .into_iter()
                .map(|(d, c, a)| (d, c, a, target.clone()))
                .collect();
            result.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            Ok(result)
        }
    }
}

/// Simplify balances to minimum number of transfers.
/// Only works when all balances are in the same currency (use with currency conversion).
pub fn simplify(balances: &[(String, String, f64, String)]) -> Vec<(String, String, f64, String)> {
    if balances.is_empty() {
        return vec![];
    }

    let currency = &balances[0].3;

    // Compute net balance per person: positive = is owed, negative = owes
    let mut net: HashMap<String, f64> = HashMap::new();
    for (debtor, creditor, amount, _) in balances {
        *net.entry(debtor.clone()).or_default() -= amount;
        *net.entry(creditor.clone()).or_default() += amount;
    }

    // Split into creditors (positive) and debtors (negative)
    let mut creditors: Vec<(String, f64)> = Vec::new();
    let mut debtors: Vec<(String, f64)> = Vec::new();
    for (name, balance) in &net {
        if *balance > 0.01 {
            creditors.push((name.clone(), *balance));
        } else if *balance < -0.01 {
            debtors.push((name.clone(), -balance));
        }
    }

    // Sort by amount descending for greedy matching
    creditors.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    debtors.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    // Greedy: match largest debtor with largest creditor
    let mut result = Vec::new();
    let mut ci = 0;
    let mut di = 0;
    while ci < creditors.len() && di < debtors.len() {
        let transfer = creditors[ci].1.min(debtors[di].1);
        if transfer > 0.01 {
            result.push((
                debtors[di].0.clone(),
                creditors[ci].0.clone(),
                transfer,
                currency.clone(),
            ));
        }
        creditors[ci].1 -= transfer;
        debtors[di].1 -= transfer;
        if creditors[ci].1 < 0.01 {
            ci += 1;
        }
        if debtors[di].1 < 0.01 {
            di += 1;
        }
    }

    result.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    result
}

pub fn print_balances(balances: &[(String, String, f64, String)], filter: Option<&str>) {
    let filtered: Vec<_> = balances
        .iter()
        .filter(|(debtor, creditor, _, _)| {
            filter.is_none_or(|f| {
                let f = f.to_lowercase();
                debtor == &f || creditor == &f
            })
        })
        .collect();

    if filtered.is_empty() {
        println!("All settled up!");
        return;
    }

    for (debtor, creditor, amount, currency) in &filtered {
        println!("{} owes {} {:.2} {}", debtor, creditor, amount, currency);
    }
}
