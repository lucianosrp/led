//! Money in whole minor units (cents, yen). No floating point is ever added up.
//! `web/money.js` does the same sums for entries made offline: both are held to
//! `tests/split.json`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Most an entry can be, in minor units: a hundred billion with cents.
pub const MAX_AMOUNT: i64 = 10_000_000_000_000;

/// Decimals a currency has.
pub fn digits(ccy: &str) -> u32 {
    match ccy {
        "BIF" | "CLP" | "DJF" | "GNF" | "ISK" | "JPY" | "KMF" | "KRW" | "PYG" | "RWF" | "UGX" | "VND" | "VUV"
        | "XAF" | "XOF" | "XPF" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

/// Share `total` out by weight. Always adds up to `total`: the units left after
/// rounding down go to the largest remainders, earlier people first.
pub fn allocate(total: i64, weights: &[i64]) -> Vec<i64> {
    let sum: i128 = weights.iter().map(|w| i128::from((*w).max(0))).sum();
    if sum == 0 {
        return vec![0; weights.len()];
    }
    let mut out = Vec::with_capacity(weights.len());
    let mut rest: Vec<(i128, usize)> = Vec::with_capacity(weights.len());
    for (i, w) in weights.iter().enumerate() {
        let x = i128::from(total) * i128::from((*w).max(0));
        out.push((x / sum) as i64);
        rest.push((x % sum, i));
    }
    let left = (total - out.iter().sum::<i64>()) as usize;
    rest.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, i) in rest.into_iter().take(left) {
        out[i] += 1;
    }
    out
}

/// An amount in another currency's minor units. `rate`: how many `to` one `from` buys.
pub fn convert(amount: i64, rate: f64, from: &str, to: &str) -> i64 {
    let up = 10f64.powi(digits(to) as i32);
    let down = 10f64.powi(digits(from) as i32);
    (amount as f64 * rate * up / down).round() as i64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// the same for everyone
    Equal,
    /// by weight: 2 and 1, or 67.75 and 32.25
    Shares,
    /// each part given, in the entry's currency (minor units)
    Exact,
}

/// Who an entry is for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Split {
    pub mode: Mode,
    pub of: BTreeMap<String, f64>,
}

impl Split {
    /// How much each person weighs, in `order` (the group's), or why it can't be
    /// split. The parts of any total, in any currency, are [`allocate`]d by these.
    pub fn weights(&self, amount: i64, order: &[String]) -> Result<Vec<(String, i64)>, String> {
        if self.of.is_empty() {
            return Err("Choose who it is for".into());
        }
        if self.of.keys().any(|m| !order.contains(m)) {
            return Err("Someone in the split isn't in the group".into());
        }
        if self.of.values().any(|v| !v.is_finite() || *v < 0.0 || *v > 1e13) {
            return Err("A part can't be negative".into());
        }
        let weight = |v: f64| match self.mode {
            Mode::Equal => 1,
            Mode::Shares => (v.min(1e9) * 10_000.0).round() as i64,
            Mode::Exact => v.round() as i64,
        };
        let w: Vec<(String, i64)> = order.iter().filter_map(|m| self.of.get(m).map(|v| (m.clone(), weight(*v)))).collect();
        let sum: i64 = w.iter().map(|x| x.1).sum();
        match self.mode {
            Mode::Exact if sum != amount => Err("The parts don't add up to the amount".into()),
            Mode::Shares if sum == 0 => Err("Give someone a share".into()),
            _ => Ok(w),
        }
    }

    /// Each person's part of `total`; `amount` is what was split.
    pub fn parts(&self, amount: i64, total: i64, order: &[String]) -> Result<Vec<(String, i64)>, String> {
        let (who, w): (Vec<String>, Vec<i64>) = self.weights(amount, order)?.into_iter().unzip();
        Ok(who.into_iter().zip(allocate(total, &w)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn same_sums_as_the_page() {
        let cases: Value = serde_json::from_str(include_str!("../tests/split.json")).unwrap();
        for c in cases["allocate"].as_array().unwrap() {
            let w: Vec<i64> = serde_json::from_value(c["weights"].clone()).unwrap();
            let want: Vec<i64> = serde_json::from_value(c["parts"].clone()).unwrap();
            assert_eq!(allocate(c["total"].as_i64().unwrap(), &w), want, "{c}");
        }
        for c in cases["convert"].as_array().unwrap() {
            let got = convert(
                c["amount"].as_i64().unwrap(),
                c["rate"].as_f64().unwrap(),
                c["from"].as_str().unwrap(),
                c["to"].as_str().unwrap(),
            );
            assert_eq!(got, c["is"].as_i64().unwrap(), "{c}");
        }
        for c in cases["split"].as_array().unwrap() {
            let s: Split = serde_json::from_value(c["split"].clone()).unwrap();
            let order: Vec<String> = serde_json::from_value(c["order"].clone()).unwrap();
            let amount = c["amount"].as_i64().unwrap();
            let got = s.parts(amount, c["total"].as_i64().unwrap_or(amount), &order).ok();
            let want: Option<Vec<(String, i64)>> = serde_json::from_value(c["parts"].clone()).unwrap();
            assert_eq!(got, want, "{c}");
        }
    }

    #[test]
    fn nothing_is_lost_or_made_up() {
        let mut x: u64 = 7;
        let mut rnd = |n: u64| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (x >> 33) % n
        };
        for _ in 0..20_000 {
            let n = 1 + rnd(9) as usize;
            let mut w: Vec<i64> = (0..n).map(|_| rnd(1_000_000) as i64).collect();
            w[0] += 1;
            let total = rnd(10_000_000_000) as i64;
            let p = allocate(total, &w);
            assert_eq!(p.iter().sum::<i64>(), total);
            assert!(p.iter().all(|v| *v >= 0));
        }
        assert_eq!(allocate(MAX_AMOUNT, &[10_000_000_000_000, 1]).iter().sum::<i64>(), MAX_AMOUNT);
    }
}
