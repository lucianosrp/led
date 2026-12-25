//! Expenses as text: the lines `import` reads and `export` writes, CSV and JSON.

use std::fs;
use std::io::{self, Read};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::expense::{Aliases, Expense, Share};

/// Split a line into words. Quotes keep words together; inside double ones a
/// backslash keeps a quote or a backslash.
pub fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') if matches!(chars.peek(), Some('"' | '\\')) => word.get_or_insert_default().extend(chars.next()),
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, c) if c.is_whitespace() => out.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    out.extend(word);
    out
}

/// One word for [`words`], in quotes when it needs them.
fn word(s: &str) -> String {
    let plain = !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || "-_.,:/%+&()!?@".contains(c));
    if plain { s.to_string() } else { format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")) }
}

/// The line that records this expense again.
pub fn to_line(e: &Expense) -> String {
    let mut out = vec![];
    let payer_first = e.participants.iter().filter(|p| p.name == e.payer).chain(e.participants.iter().filter(|p| p.name != e.payer));
    for p in payer_first {
        out.push(match p.share {
            Share::Equal => word(&p.name),
            Share::Percent(v) => word(&format!("{}:{v}%", p.name)),
            Share::Fixed(v) => word(&format!("{}:{v}", p.name)),
        });
    }
    out.extend([e.amount.to_string(), e.currency.clone(), word(&e.label)]);
    if let Some(at) = e.at.get(..16) {
        out.push(at.to_string());
    }
    out.join(" ")
}

/// Every line of a file, or of stdin for "-". One bad line, and nothing is taken.
pub fn read(file: &str, aliases: &Aliases) -> Result<Vec<Expense>> {
    let mut text = String::new();
    if file == "-" {
        io::stdin().read_to_string(&mut text)?;
    } else {
        text = fs::read_to_string(file).with_context(|| format!("can't open {file}"))?;
    }
    parse(&text, aliases)
}

fn parse(text: &str, aliases: &Aliases) -> Result<Vec<Expense>> {
    let lines = text.lines().map(str::trim).enumerate().filter(|(_, l)| !l.is_empty() && !l.starts_with('#'));
    lines.map(|(i, l)| Expense::parse(&words(l), aliases).with_context(|| format!("line {}: {l}", i + 1))).collect()
}

pub fn export(expenses: &[Expense], format: &str) -> Result<String> {
    Ok(match format {
        "led" => expenses.iter().map(|e| to_line(e) + "\n").collect(),
        "csv" => {
            let mut out = "id,payer,amount,currency,label,participants,created_at\n".to_string();
            for e in expenses {
                let who = serde_json::to_string(&e.participants)?;
                let cells = [&e.id.to_string(), &e.payer, &e.text(e.total()), &e.currency, &e.label, &who, &e.at];
                out += &(cells.map(|c| cell(c)).join(",") + "\n");
            }
            out
        }
        "json" => {
            let rows: Vec<Value> = expenses
                .iter()
                .map(|e| {
                    json!({"id": e.id, "payer": e.payer, "amount": e.amount, "currency": e.currency, "label": e.label,
                           "participants": e.participants, "created_at": e.at})
                })
                .collect();
            serde_json::to_string_pretty(&rows)? + "\n"
        }
        _ => bail!("'{format}' isn't a format: csv, json or led"),
    })
}

fn cell(v: &str) -> String {
    if v.contains([',', '"', '\n']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_keep_what_quotes_say() {
        assert_eq!(words("a  'b c'\t\"d 'e\" \"\" f"), ["a", "b c", "d 'e", "", "f"]);
        assert_eq!(words(r#""say \"hi\" \\ \n""#), [r#"say "hi" \ \n"#]);
    }

    #[test]
    fn what_is_exported_comes_back_the_same() {
        let text = r##"
            # a trip
            alice bob 100 USD dinner 2026-01-02
            alice:25% bob:12.5 carol 60.01 EUR "Sam's \"big\" lunch" 2026-01-03 12:30
            alice bob 1200 JPY Sam's 2026-01-04
            "mary ann" bob:0 5 GBP "#1 tea, \\o/" 2026-01-05"##;
        let text = text.replace(" Sam's 2026", " \"Sam's\" 2026");
        let all = parse(&text, &Aliases::new()).unwrap();
        assert_eq!((all.len(), all[2].label.as_str(), all[3].payer.as_str()), (4, "Sam's", "mary ann"));
        assert_eq!(parse(&export(&all, "led").unwrap(), &Aliases::new()).unwrap(), all);
        let csv = export(&all, "csv").unwrap();
        assert!(csv.contains(r#""Sam's ""big"" lunch""#) && csv.lines().count() == 5, "{csv}");
        assert_eq!(serde_json::from_str::<Value>(&export(&all, "json").unwrap()).unwrap()[2]["amount"], 1200.0);
        assert!(export(&all, "xls").is_err());
    }

    #[test]
    fn one_bad_line_says_which() {
        let e = parse("a b 1 USD x\n\na b USD x\n", &Aliases::new()).unwrap_err();
        assert_eq!(format!("{e:#}"), "line 3: a b USD x: there is no amount in it");
    }
}
