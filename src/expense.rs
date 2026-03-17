use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// How a participant's share is specified.
/// - Equal: default, splits remainder equally
/// - Percent: e.g. bob:50% means bob pays 50% of total
/// - Fixed: e.g. bob:10 means bob pays exactly 10 in the currency
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ShareMode {
    Equal,
    Percent(f64),
    Fixed(f64),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Participant {
    pub name: String,
    pub share: ShareMode,
}

#[derive(Debug, Clone)]
pub struct Expense {
    pub payer: String,
    pub participants: Vec<Participant>,
    pub amount: f64,
    pub currency: String,
    pub label: String,
    pub timestamp: Option<String>,
}

impl Expense {
    /// Parse from positional args: <payer> <participants...> <amount> <currency> <label>
    pub fn parse(args: &[String]) -> Result<Self> {
        if args.len() < 4 {
            bail!("Usage: led <payer> [participants...] <amount> <currency> <label>");
        }

        // Find the amount: first arg that parses as f64
        let amount_idx = args
            .iter()
            .position(|a| a.parse::<f64>().is_ok())
            .ok_or_else(|| anyhow::anyhow!("No numeric amount found"))?;

        if amount_idx == 0 {
            bail!("First argument must be the payer, not a number");
        }

        if amount_idx + 2 >= args.len() {
            bail!("Expected <amount> <currency> <label> at the end");
        }

        let payer = args[0].to_lowercase();
        let amount: f64 = args[amount_idx].parse()?;
        let currency = args[amount_idx + 1].to_uppercase();

        // Parse tail: label [date] [time]
        let tail = &args[amount_idx + 2..];
        let (label, timestamp) = parse_label_and_timestamp(tail)?;

        // Parse participants (args[1..amount_idx])
        let mut participants = Vec::new();
        for arg in &args[1..amount_idx] {
            participants.push(parse_participant(arg)?);
        }

        // Add payer as participant with equal share if not already listed
        if !participants.iter().any(|p| p.name == payer) {
            participants.insert(
                0,
                Participant {
                    name: payer.clone(),
                    share: ShareMode::Equal,
                },
            );
        }

        if amount <= 0.0 {
            bail!("Amount must be positive");
        }

        let expense = Expense {
            payer,
            participants,
            amount,
            currency,
            label,
            timestamp,
        };

        // Validate percentages and fixed amounts
        expense.validate()?;

        Ok(expense)
    }

    fn validate(&self) -> Result<()> {
        let total_pct: f64 = self
            .participants
            .iter()
            .filter_map(|p| match p.share {
                ShareMode::Percent(pct) => Some(pct),
                _ => None,
            })
            .sum();

        if total_pct > 100.0 {
            bail!("Percentages sum to {:.0}%, exceeds 100%", total_pct);
        }

        let total_fixed: f64 = self
            .participants
            .iter()
            .filter_map(|p| match p.share {
                ShareMode::Fixed(amt) => Some(amt),
                _ => None,
            })
            .sum();

        if total_fixed > self.amount {
            bail!(
                "Fixed amounts sum to {:.2}, exceeds total {:.2}",
                total_fixed,
                self.amount
            );
        }

        Ok(())
    }

    /// Compute each participant's share.
    ///
    /// 1. Fixed amounts are subtracted from the total first.
    /// 2. Percentage shares are computed from the original total.
    /// 3. The remainder is split equally among Equal participants.
    pub fn shares(&self) -> Vec<(String, f64)> {
        let total_fixed: f64 = self
            .participants
            .iter()
            .filter_map(|p| match p.share {
                ShareMode::Fixed(amt) => Some(amt),
                _ => None,
            })
            .sum();

        let total_pct: f64 = self
            .participants
            .iter()
            .filter_map(|p| match p.share {
                ShareMode::Percent(pct) => Some(pct),
                _ => None,
            })
            .sum();

        let pct_amount = self.amount * total_pct / 100.0;
        let remainder = self.amount - total_fixed - pct_amount;

        let equal_count = self
            .participants
            .iter()
            .filter(|p| p.share == ShareMode::Equal)
            .count();

        let equal_share = if equal_count > 0 && remainder > 0.0 {
            remainder / equal_count as f64
        } else {
            0.0
        };

        self.participants
            .iter()
            .map(|p| {
                let share = match p.share {
                    ShareMode::Fixed(amt) => amt,
                    ShareMode::Percent(pct) => self.amount * pct / 100.0,
                    ShareMode::Equal => equal_share,
                };
                (p.name.clone(), share)
            })
            .collect()
    }

    /// Returns a human-readable summary of this expense.
    pub fn summary(&self) -> String {
        let ts = self
            .timestamp
            .as_deref()
            .map(|t| format!(" on {}", t))
            .unwrap_or_default();
        let mut lines = vec![format!(
            "{} paid {:.2} {} for \"{}\"{}",
            self.payer, self.amount, self.currency, self.label, ts
        )];
        lines.push("Split:".to_string());
        for (name, share) in self.shares() {
            let suffix = if name == self.payer {
                " (payer)".to_string()
            } else {
                format!(" → owes {} {:.2} {}", self.payer, share, self.currency)
            };
            lines.push(format!("  {}: {:.2} {}{}", name, share, self.currency, suffix));
        }
        lines.join("\n")
    }
}

/// Check if a string matches YYYY-MM-DD
fn is_date(s: &str) -> bool {
    s.len() == 10
        && s.as_bytes()[4] == b'-'
        && s.as_bytes()[7] == b'-'
        && s[0..4].chars().all(|c| c.is_ascii_digit())
        && s[5..7].chars().all(|c| c.is_ascii_digit())
        && s[8..10].chars().all(|c| c.is_ascii_digit())
}

/// Check if a string matches HH:MM
fn is_time(s: &str) -> bool {
    s.len() == 5
        && s.as_bytes()[2] == b':'
        && s[0..2].chars().all(|c| c.is_ascii_digit())
        && s[3..5].chars().all(|c| c.is_ascii_digit())
}

/// Parse tail args into (label, optional timestamp).
/// Supports: "dinner", "dinner 2026-06-01", "dinner 2026-06-01 10:00"
fn parse_label_and_timestamp(tail: &[String]) -> Result<(String, Option<String>)> {
    if tail.is_empty() {
        bail!("Label is required");
    }

    let len = tail.len();

    // Check for "... date time" at the end
    if len >= 3 && is_date(&tail[len - 2]) && is_time(&tail[len - 1]) {
        let label = tail[..len - 2].join(" ");
        let ts = format!("{} {}", tail[len - 2], tail[len - 1]);
        if label.is_empty() {
            bail!("Label is required");
        }
        return Ok((label, Some(ts)));
    }

    // Check for "... date" at the end
    if len >= 2 && is_date(&tail[len - 1]) {
        let label = tail[..len - 1].join(" ");
        let ts = format!("{} 00:00", tail[len - 1]);
        if label.is_empty() {
            bail!("Label is required");
        }
        return Ok((label, Some(ts)));
    }

    // No timestamp
    Ok((tail.join(" "), None))
}

/// Parse participant arg:
/// - "bob" → Equal share
/// - "bob:50%" → 50% of total
/// - "bob:10" → fixed 10 units
fn parse_participant(arg: &str) -> Result<Participant> {
    if let Some((name, spec)) = arg.rsplit_once(':') {
        let name = name.to_lowercase();
        if name.is_empty() {
            bail!("Empty participant name in '{}'", arg);
        }

        if let Some(pct_str) = spec.strip_suffix('%') {
            let pct: f64 = pct_str
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid percentage in '{}'", arg))?;
            if pct < 0.0 {
                bail!("Percentage cannot be negative in '{}'", arg);
            }
            Ok(Participant {
                name,
                share: ShareMode::Percent(pct),
            })
        } else {
            let amount: f64 = spec
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid amount in '{}'", arg))?;
            if amount < 0.0 {
                bail!("Amount cannot be negative in '{}'", arg);
            }
            Ok(Participant {
                name,
                share: ShareMode::Fixed(amount),
            })
        }
    } else {
        Ok(Participant {
            name: arg.to_lowercase(),
            share: ShareMode::Equal,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn equal_split_two() {
        let e = Expense::parse(&args("alice bob 100 USD dinner")).unwrap();
        assert_eq!(e.payer, "alice");
        assert_eq!(e.participants.len(), 2);
        assert_eq!(e.amount, 100.0);
        let shares = e.shares();
        assert_eq!(shares[0], ("alice".into(), 50.0));
        assert_eq!(shares[1], ("bob".into(), 50.0));
    }

    #[test]
    fn equal_split_three() {
        let e = Expense::parse(&args("alice bob carol 234 USD trip")).unwrap();
        assert_eq!(e.participants.len(), 3);
        assert_eq!(e.amount, 234.0);
        let shares = e.shares();
        assert_eq!(shares[0], ("alice".into(), 78.0));
        assert_eq!(shares[1], ("bob".into(), 78.0));
        assert_eq!(shares[2], ("carol".into(), 78.0));
    }

    #[test]
    fn percentage_split() {
        // bob pays 70%, alice gets the rest equally (she's the only Equal)
        let e = Expense::parse(&args("alice bob:70% 100 USD dinner")).unwrap();
        let shares = e.shares();
        assert_eq!(shares[0], ("alice".into(), 30.0));
        assert_eq!(shares[1], ("bob".into(), 70.0));
    }

    #[test]
    fn fixed_amount() {
        // bob pays exactly 80 USD, alice gets the rest
        let e = Expense::parse(&args("alice bob:80 100 USD dinner")).unwrap();
        let shares = e.shares();
        assert_eq!(shares[0], ("alice".into(), 20.0));
        assert_eq!(shares[1], ("bob".into(), 80.0));
    }

    #[test]
    fn full_fixed() {
        // bob pays exactly 100 (full amount), alice pays 0
        let e = Expense::parse(&args("alice bob:100 100 USD gift")).unwrap();
        let shares = e.shares();
        assert_eq!(shares[0], ("alice".into(), 0.0));
        assert_eq!(shares[1], ("bob".into(), 100.0));
    }

    #[test]
    fn zero_fixed() {
        // bob pays 0, alice covers everything
        let e = Expense::parse(&args("alice bob:0 100 USD gift")).unwrap();
        let shares = e.shares();
        assert_eq!(shares[0], ("alice".into(), 100.0));
        assert_eq!(shares[1], ("bob".into(), 0.0));
    }

    #[test]
    fn mixed_fixed_and_equal() {
        // bob pays 60 fixed, alice and carol split the remaining 40 equally
        let e = Expense::parse(&args("alice bob:60 carol 100 USD trip")).unwrap();
        let shares = e.shares();
        assert_eq!(shares[0], ("alice".into(), 20.0));
        assert_eq!(shares[1], ("bob".into(), 60.0));
        assert_eq!(shares[2], ("carol".into(), 20.0));
    }

    #[test]
    fn mixed_pct_and_equal() {
        // bob pays 50%, alice and carol split the remaining 50% equally
        let e = Expense::parse(&args("alice bob:50% carol 300 USD trip")).unwrap();
        let shares = e.shares();
        assert_eq!(shares[0], ("alice".into(), 75.0));
        assert_eq!(shares[1], ("bob".into(), 150.0));
        assert_eq!(shares[2], ("carol".into(), 75.0));
    }

    #[test]
    fn multi_word_label() {
        let e = Expense::parse(&args("alice bob 50 EUR fancy dinner")).unwrap();
        assert_eq!(e.label, "fancy dinner");
        assert_eq!(e.timestamp, None);
    }

    #[test]
    fn with_date() {
        let e = Expense::parse(&args("alice bob 100 USD dinner 2026-06-01")).unwrap();
        assert_eq!(e.label, "dinner");
        assert_eq!(e.timestamp, Some("2026-06-01 00:00".into()));
    }

    #[test]
    fn with_date_and_time() {
        let e = Expense::parse(&args("alice bob 100 USD dinner 2026-06-01 10:00")).unwrap();
        assert_eq!(e.label, "dinner");
        assert_eq!(e.timestamp, Some("2026-06-01 10:00".into()));
    }

    #[test]
    fn multi_word_label_with_date() {
        let e = Expense::parse(&args("alice bob 50 EUR fancy dinner 2026-01-15 18:30")).unwrap();
        assert_eq!(e.label, "fancy dinner");
        assert_eq!(e.timestamp, Some("2026-01-15 18:30".into()));
    }

    #[test]
    fn pct_over_100_fails() {
        let result = Expense::parse(&args("alice bob:60% carol:50% 100 USD trip"));
        assert!(result.is_err());
    }

    #[test]
    fn fixed_over_total_fails() {
        let result = Expense::parse(&args("alice bob:80 carol:30 100 USD trip"));
        assert!(result.is_err());
    }
}
