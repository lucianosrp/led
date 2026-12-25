mod balance;
mod confirm;
mod db;
mod expense;
mod fx;
mod tricount;

use std::io::{self, BufRead};

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "led", about = "Track shared expenses from your terminal")]
struct Cli {
    /// Skip confirmation prompt
    #[arg(short = 'y', global = true)]
    yes: bool,

    /// Preview what would happen without making changes
    #[arg(short = 'n', long = "dry-run", global = true)]
    dry_run: bool,

    #[command(subcommand)]
    command: Option<Command>,

    /// Positional args: <payer> [participants...] <amount> <currency> <label>
    #[arg(trailing_var_arg = true)]
    args: Vec<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Show balances (who owes whom). Use "led balance USD" to convert all to USD.
    Balance {
        /// Target currency to convert to, or person name to filter
        args: Vec<String>,

        /// Simplify to minimum number of transfers (requires a target currency)
        #[arg(long)]
        simplify: bool,

        /// Show last N expenses only
        #[arg(long)]
        last: Option<usize>,
    },
    /// List all recorded expenses
    List {
        /// Show only the last N expenses
        #[arg(long)]
        last: Option<usize>,
    },
    /// Show a comprehensive summary of the ledger
    Status,
    /// Search expenses by label, payer, or date
    Search {
        /// Search term
        term: String,
    },
    /// Show details of a single expense
    Show {
        /// Expense ID
        id: i64,
    },
    /// Undo the last added expense
    Undo,
    /// Remove an expense by ID, or all expenses for a person
    Rm {
        /// Expense ID or person name
        target: String,
    },
    /// Re-index expense IDs to be sequential (1, 2, 3, ...)
    Reidx,
    /// Import expenses from a file (one per line), or stdin with "-"
    Import {
        /// File path, or "-" for stdin
        file: String,
    },
    /// Pull exchange rates: led fx pull EURUSD 2021 or led fx pull EURUSD 2021-now
    Fx {
        #[command(subcommand)]
        action: FxAction,
    },
    /// Export expenses as CSV, JSON, or LED format
    Export {
        /// Output format: csv, json, or led
        format: String,
    },
    /// Sync with a Tricount: pull, push, remote listing, remote rm
    Tricount {
        #[command(subcommand)]
        action: TricountAction,
    },
    /// Manage aliases: led alias a alice, led alias friends bob carol, led alias list, led alias rm a
    Alias {
        /// Action or alias name: "list", "rm", or alias to set
        args: Vec<String>,
    },
}

#[derive(Subcommand)]
enum TricountAction {
    /// Pull expenses from a Tricount into LED (same as old `led tricount <key>`)
    Pull {
        /// Tricount share link or key (e.g. tISWyMCgrIMgFuxudZ)
        key: String,
    },
    /// Push local LED expenses to a Tricount (may create duplicates; naive push)
    Push {
        /// Tricount share link or key
        key: String,
        /// Push only a single LED expense by ID
        #[arg(long)]
        id: Option<i64>,
    },
    /// List remote Tricount entries with their integer IDs (needed for `rm`)
    Remote {
        /// Tricount share link or key
        key: String,
    },
    /// Delete a remote Tricount entry by integer ID
    Rm {
        /// Tricount share link or key
        key: String,
        /// Remote entry integer ID (from `led tricount remote`)
        entry_id: i64,
    },
}

#[derive(Subcommand)]
enum FxAction {
    /// Show local FX data summary
    Status,
    /// Pull historical rates: led fx pull EURUSD 2021 or EURUSD 2021-now
    Pull {
        /// Currency pair (e.g. EURUSD)
        pair: String,
        /// Year (2021), year range (2021-2023), or year-now (2021-now)
        range: String,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let (_db, conn) = db::init().await?;

    match cli.command {
        Some(Command::Balance { args, simplify, last: _ }) => {
            // If arg is a currency (3 uppercase chars), convert all balances to it
            let (target_currency, filter_name) = match args.first().map(|s| s.as_str()) {
                Some(arg) if arg.len() == 3 && arg.chars().all(|c| c.is_ascii_uppercase()) => {
                    (Some(arg), args.get(1).map(|s| s.as_str()))
                }
                Some(arg) => (None, Some(arg)),
                None => (None, None),
            };
            if simplify && target_currency.is_none() {
                anyhow::bail!("--simplify requires a target currency, e.g.: led balance USD --simplify");
            }
            let balances = balance::compute_balances(&conn, target_currency).await?;
            let balances = if simplify {
                balance::simplify(&balances)
            } else {
                balances
            };
            balance::print_balances(&balances, filter_name);
        }
        Some(Command::List { last }) => {
            let expenses = db::list_expenses(&conn).await?;
            if expenses.is_empty() {
                println!("No expenses recorded.");
                return Ok(());
            }
            let expenses = match last {
                Some(n) => &expenses[expenses.len().saturating_sub(n)..],
                None => &expenses,
            };
            for e in expenses {
                println!(
                    "[{}] {} paid {:.2} {} for \"{}\" ({})",
                    e.id, e.payer, e.amount, e.currency, e.label, e.created_at
                );
            }
        }
        Some(Command::Status) => {
            print_status(&conn).await?;
        }
        Some(Command::Show { id }) => {
            match db::get_expense(&conn, id).await? {
                Some(e) => {
                    println!("[{}] {} paid {:.2} {} for \"{}\"", e.id, e.payer, e.amount, e.currency, e.label);
                    println!("Date: {}", e.created_at);
                    let participants: Vec<expense::Participant> =
                        serde_json::from_str(&e.participants_json)?;
                    let total_parts: f64 = participants.iter().map(|p| match &p.share {
                        expense::ShareMode::Equal => 1.0,
                        expense::ShareMode::Percent(pct) => *pct,
                        expense::ShareMode::Fixed(_) => 0.0,
                    }).sum();
                    let fixed_total: f64 = participants.iter().filter_map(|p| match &p.share {
                        expense::ShareMode::Fixed(amt) => Some(*amt),
                        _ => None,
                    }).sum();
                    let remainder = e.amount - fixed_total;
                    println!("Participants:");
                    for p in &participants {
                        let share = match &p.share {
                            expense::ShareMode::Equal => remainder / total_parts,
                            expense::ShareMode::Percent(pct) => e.amount * pct / 100.0,
                            expense::ShareMode::Fixed(amt) => *amt,
                        };
                        let mode = match &p.share {
                            expense::ShareMode::Equal => "equal".to_string(),
                            expense::ShareMode::Percent(pct) => format!("{}%", pct),
                            expense::ShareMode::Fixed(amt) => format!("fixed {:.2}", amt),
                        };
                        let marker = if p.name == e.payer { " (payer)" } else { "" };
                        println!("  {} — {:.2} {} [{}]{}", p.name, share, e.currency, mode, marker);
                    }
                }
                None => {
                    println!("No expense with ID {}.", id);
                }
            }
        }
        Some(Command::Search { term }) => {
            let expenses = db::search_expenses(&conn, &term).await?;
            if expenses.is_empty() {
                println!("No matches for \"{}\".", term);
                return Ok(());
            }
            for e in &expenses {
                println!(
                    "[{}] {} paid {:.2} {} for \"{}\" ({})",
                    e.id, e.payer, e.amount, e.currency, e.label, e.created_at
                );
            }
            println!("\n{} result(s).", expenses.len());
        }
        Some(Command::Undo) => {
            match db::last_expense(&conn).await? {
                Some(e) => {
                    let summary = format!(
                        "Undo [{}] {} paid {:.2} {} for \"{}\"",
                        e.id, e.payer, e.amount, e.currency, e.label
                    );
                    if cli.dry_run {
                        println!("[dry-run] Would undo: {}", summary);
                        return Ok(());
                    }
                    if !confirm::confirm(&summary, cli.yes) {
                        println!("Cancelled.");
                        return Ok(());
                    }
                    db::delete_expense(&conn, e.id).await?;
                    println!("Undone.");
                }
                None => {
                    println!("No expenses to undo.");
                }
            }
        }
        Some(Command::Rm { target }) => {
            if let Ok(id) = target.parse::<i64>() {
                // Remove by ID
                match db::get_expense(&conn, id).await? {
                    Some(e) => {
                        let summary = format!(
                            "Remove [{}] {} paid {:.2} {} for \"{}\"",
                            e.id, e.payer, e.amount, e.currency, e.label
                        );
                        if cli.dry_run {
                            println!("[dry-run] Would remove: {}", summary);
                            return Ok(());
                        }
                        if !confirm::confirm(&summary, cli.yes) {
                            println!("Cancelled.");
                            return Ok(());
                        }
                        db::delete_expense(&conn, id).await?;
                        println!("Removed.");
                    }
                    None => {
                        println!("No expense with ID {}.", id);
                    }
                }
            } else {
                // Remove by person name
                let expenses = db::search_expenses(&conn, &target).await?;
                let count = expenses.iter().filter(|e| {
                    e.payer == target.to_lowercase() || {
                        serde_json::from_str::<Vec<expense::Participant>>(&e.participants_json)
                            .map(|ps| ps.iter().any(|p| p.name == target.to_lowercase()))
                            .unwrap_or(false)
                    }
                }).count();

                if count == 0 {
                    println!("No expenses involving \"{}\".", target);
                    return Ok(());
                }

                let summary = format!("Remove all {} expenses involving \"{}\"", count, target);
                if cli.dry_run {
                    println!("[dry-run] Would {}", summary.to_lowercase());
                    return Ok(());
                }
                if !confirm::confirm(&summary, cli.yes) {
                    println!("Cancelled.");
                    return Ok(());
                }
                let removed = db::delete_by_person(&conn, &target).await?;
                println!("Removed {} expenses.", removed);
            }
        }
        Some(Command::Reidx) => {
            let count = db::reindex(&conn).await?;
            println!("Re-indexed {} expenses.", count);
        }
        Some(Command::Fx { action }) => match action {
            FxAction::Status => {
                fx::status(&conn).await?;
            }
            FxAction::Pull { pair, range } => {
                let (from, to) = parse_fx_range(&range)?;
                println!("Pulling {} rates from {} to {}...", pair, from, to);
                let count = fx::pull(&conn, &pair, &from, &to).await?;
                println!("Stored {} daily rates.", count);
            }
        },
        Some(Command::Import { file }) => {
            let lines = read_import_lines(&file)?;
            batch_import(&conn, &lines).await?;
        }
        Some(Command::Export { format }) => {
            let expenses = db::list_expenses(&conn).await?;
            if expenses.is_empty() {
                println!("No expenses recorded.");
                return Ok(());
            }
            match format.as_str() {
                "csv" => {
                    println!("id,payer,amount,currency,label,participants,created_at");
                    for e in &expenses {
                        // Escape label for CSV
                        let label = e.label.replace('"', "\"\"");
                        println!(
                            "{},{},{:.2},{},\"{}\",\"{}\",{}",
                            e.id, e.payer, e.amount, e.currency, label,
                            e.participants_json.replace('"', "\"\""),
                            e.created_at
                        );
                    }
                }
                "json" => {
                    let rows: Vec<serde_json::Value> = expenses
                        .iter()
                        .map(|e| {
                            serde_json::json!({
                                "id": e.id,
                                "payer": e.payer,
                                "amount": e.amount,
                                "currency": e.currency,
                                "label": e.label,
                                "participants": serde_json::from_str::<serde_json::Value>(&e.participants_json).unwrap_or_default(),
                                "created_at": e.created_at,
                            })
                        })
                        .collect();
                    println!("{}", serde_json::to_string_pretty(&rows)?);
                }
                "led" => {
                    for e in &expenses {
                        let participants: Vec<expense::Participant> =
                            serde_json::from_str(&e.participants_json)?;
                        let mut parts = Vec::new();
                        for p in &participants {
                            let s = match &p.share {
                                expense::ShareMode::Equal => {
                                    if p.name == e.payer { continue } else { p.name.clone() }
                                }
                                expense::ShareMode::Percent(pct) => format!("{}:{}%", p.name, pct),
                                expense::ShareMode::Fixed(amt) => format!("{}:{}", p.name, amt),
                            };
                            parts.push(s);
                        }
                        let label = if e.label.contains(' ') {
                            format!("\"{}\"", e.label)
                        } else {
                            e.label.clone()
                        };
                        let ts = if e.created_at.len() >= 16 {
                            format!(" {} {}", &e.created_at[..10], &e.created_at[11..16])
                        } else {
                            String::new()
                        };
                        println!(
                            "{} {} {} {} {}{}",
                            e.payer,
                            parts.join(" "),
                            e.amount,
                            e.currency,
                            label,
                            ts
                        );
                    }
                }
                _ => anyhow::bail!("Unknown format '{}'. Use: csv, json, or led", format),
            }
        }
        Some(Command::Tricount { action }) => match action {
            TricountAction::Pull { key } => {
                let lines = tricount::pull_tricount(&key).await?;
                if lines.is_empty() {
                    println!("No expenses found.");
                    return Ok(());
                }
                for line in &lines {
                    println!("{}", line);
                }
                println!();
                if cli.dry_run {
                    println!("[dry-run] Would import {} expenses.", lines.len());
                    return Ok(());
                }
                if !confirm::confirm(
                    &format!("Import {} expenses?", lines.len()),
                    cli.yes,
                ) {
                    println!(
                        "Cancelled. You can save the output above to a file and use `led import`."
                    );
                    return Ok(());
                }
                batch_import(&conn, &lines).await?;
            }
            TricountAction::Push { key, id } => {
                let expenses = match id {
                    Some(id) => match db::get_expense(&conn, id).await? {
                        Some(e) => vec![e],
                        None => {
                            println!("No expense with ID {}.", id);
                            return Ok(());
                        }
                    },
                    None => db::list_expenses(&conn).await?,
                };
                if expenses.is_empty() {
                    println!("No local expenses to push.");
                    return Ok(());
                }
                let summary = format!(
                    "Push {} local LED expense(s) to Tricount (naive — may create duplicates)",
                    expenses.len()
                );
                if cli.dry_run {
                    println!("[dry-run] Would {}", summary.to_lowercase());
                    for e in &expenses {
                        println!("  [{}] {} {:.2} {} \"{}\"", e.id, e.payer, e.amount, e.currency, e.label);
                    }
                    return Ok(());
                }
                if !confirm::confirm(&summary, cli.yes) {
                    println!("Cancelled.");
                    return Ok(());
                }
                let report = tricount::push_expenses(&key, &expenses).await?;
                println!(
                    "\nPushed: {}, Skipped: {}",
                    report.pushed.len(),
                    report.skipped.len()
                );
                if !report.skipped.is_empty() {
                    println!("Skipped:");
                    for (led_id, reason) in &report.skipped {
                        println!("  [{}] {}", led_id, reason);
                    }
                }
            }
            TricountAction::Remote { key } => {
                let (title, currency, entries) = tricount::list_remote(&key).await?;
                if entries.is_empty() {
                    println!("Remote \"{}\" ({}) — no entries", title, currency);
                    return Ok(());
                }
                println!("Remote \"{}\" ({}) — {} entries", title, currency, entries.len());
                for e in &entries {
                    println!(
                        "  [{}] {} paid {:.2} {} for \"{}\" ({})",
                        e.id, e.payer_name, e.amount, e.currency, e.description, e.date
                    );
                }
            }
            TricountAction::Rm { key, entry_id } => {
                if cli.dry_run {
                    println!("[dry-run] Would delete remote entry {}.", entry_id);
                    return Ok(());
                }
                let summary = format!("Delete remote Tricount entry {}", entry_id);
                if !confirm::confirm(&summary, cli.yes) {
                    println!("Cancelled.");
                    return Ok(());
                }
                tricount::delete_remote(&key, entry_id).await?;
                println!("Deleted remote entry {}.", entry_id);
            }
        },
        Some(Command::Alias { args }) => {
            match args.first().map(|s| s.as_str()) {
                Some("list") | None => {
                    let aliases = db::list_aliases(&conn).await?;
                    if aliases.is_empty() {
                        println!("No aliases. Set one: led alias a alice");
                    } else {
                        for (alias, names) in &aliases {
                            println!("  {} = {}", alias, names);
                        }
                    }
                }
                Some("rm") => {
                    let alias = args.get(1).ok_or_else(|| anyhow::anyhow!("Usage: led alias rm <name>"))?;
                    if db::remove_alias(&conn, alias).await? {
                        println!("Removed alias \"{}\".", alias);
                    } else {
                        println!("No alias \"{}\".", alias);
                    }
                }
                Some(alias) => {
                    if args.len() < 2 {
                        anyhow::bail!("Usage: led alias <short> <name...>\nExample: led alias a alice\nExample: led alias friends bob carol");
                    }
                    let names: Vec<String> = args[1..].iter().map(|s| s.to_lowercase()).collect();
                    db::set_alias(&conn, alias, &names).await?;
                    println!("{} = {}", alias.to_lowercase(), names.join(" "));
                }
            }
        }
        None => {
            if cli.args.is_empty() {
                Cli::parse_from(["led", "--help"]);
                return Ok(());
            }
            // Expand aliases in args
            let aliases = db::load_aliases(&conn).await?;
            let mut expanded_args = Vec::new();
            for arg in &cli.args {
                if let Some(names) = aliases.get(&arg.to_lowercase()) {
                    expanded_args.extend(names.clone());
                } else {
                    expanded_args.push(arg.clone());
                }
            }
            let exp = match expense::Expense::parse(&expanded_args) {
                Ok(exp) => exp,
                Err(e) => {
                    eprintln!("Error: {}\n", e);
                    eprintln!("Did you mean a command? Available: balance, list, status, rm, reidx, import, export, tricount, fx");
                    eprintln!("Or add an expense: led <payer> <participants...> <amount> <currency> <label>");
                    std::process::exit(1);
                }
            };
            if cli.dry_run {
                println!("[dry-run] Would record: {}", exp.summary());
                return Ok(());
            }
            if !confirm::confirm(&exp.summary(), cli.yes) {
                println!("Cancelled.");
                return Ok(());
            }
            db::insert_expense(&conn, &exp).await?;
            println!("Recorded.");
        }
    }

    Ok(())
}

async fn print_status(conn: &turso::Connection) -> Result<()> {
    let expenses = db::list_expenses(conn).await?;

    if expenses.is_empty() {
        println!("Empty ledger. Add an expense: led <payer> <participants...> <amount> <currency> <label>");
        return Ok(());
    }

    // Basic stats
    println!("Expenses: {}", expenses.len());

    // Date range
    let first = &expenses.first().unwrap().created_at;
    let last = &expenses.last().unwrap().created_at;
    println!("Period:   {} → {}", &first[..10], &last[..10]);

    // People
    let mut people = std::collections::HashSet::new();
    for e in &expenses {
        people.insert(e.payer.clone());
        if let Ok(participants) = serde_json::from_str::<Vec<expense::Participant>>(&e.participants_json) {
            for p in &participants {
                people.insert(p.name.clone());
            }
        }
    }
    let mut people: Vec<_> = people.into_iter().collect();
    people.sort();
    println!("People:   {} ({})", people.len(), people.join(", "));

    // Per-currency totals
    let mut by_currency: std::collections::HashMap<String, (f64, usize)> = std::collections::HashMap::new();
    for e in &expenses {
        let entry = by_currency.entry(e.currency.clone()).or_default();
        entry.0 += e.amount;
        entry.1 += 1;
    }
    let mut currencies: Vec<_> = by_currency.into_iter().collect();
    currencies.sort_by(|a, b| b.1.1.cmp(&a.1.1));
    println!("\nBy currency:");
    for (currency, (total, count)) in &currencies {
        println!("  {} — {} expenses, {:.2} total", currency, count, total);
    }

    // Top spenders
    let mut by_payer: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    for e in &expenses {
        *by_payer.entry(e.payer.clone()).or_default() += e.amount;
    }
    // Convert to common currency if multiple currencies exist
    if currencies.len() == 1 {
        let mut spenders: Vec<_> = by_payer.into_iter().collect();
        spenders.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let ccy = &currencies[0].0;
        println!("\nTop spenders:");
        for (name, total) in &spenders {
            println!("  {} — {:.2} {}", name, total, ccy);
        }
    }

    // Balances summary
    let balances = balance::compute_balances(conn, None).await?;
    if !balances.is_empty() {
        println!("\nOutstanding balances:");
        for (debtor, creditor, amount, currency) in &balances {
            println!("  {} owes {} {:.2} {}", debtor, creditor, amount, currency);
        }
    } else {
        println!("\nAll settled up!");
    }

    // FX data
    println!();
    fx::status(conn).await?;

    Ok(())
}

/// Parse range: "2021" -> (2021-01-01, 2021-12-31), "2021-2023" -> (2021-01-01, 2023-12-31), "2021-now" -> (2021-01-01, now)
fn parse_fx_range(range: &str) -> Result<(String, String)> {
    if let Some((start, end)) = range.split_once('-')
        && start.len() == 4
        && start.chars().all(|c| c.is_ascii_digit())
    {
        if end == "now" {
            return Ok((format!("{}-01-01", start), "now".to_string()));
        }
        if end.len() == 4 && end.chars().all(|c| c.is_ascii_digit()) {
            return Ok((format!("{}-01-01", start), format!("{}-12-31", end)));
        }
    }
    // Single year
    if range.len() == 4 && range.chars().all(|c| c.is_ascii_digit()) {
        return Ok((format!("{}-01-01", range), format!("{}-12-31", range)));
    }
    anyhow::bail!("Invalid range '{}'. Use: 2021, 2021-2023, or 2021-now", range);
}

fn read_import_lines(file: &str) -> Result<Vec<String>> {
    let reader: Box<dyn BufRead> = if file == "-" {
        Box::new(io::stdin().lock())
    } else {
        let f = std::fs::File::open(file)
            .map_err(|e| anyhow::anyhow!("Cannot open '{}': {}", file, e))?;
        Box::new(io::BufReader::new(f))
    };

    Ok(reader
        .lines()
        .collect::<io::Result<Vec<_>>>()?
        .into_iter()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect())
}

async fn batch_import(conn: &turso::Connection, lines: &[String]) -> Result<()> {
    if lines.is_empty() {
        println!("No expenses to import.");
        return Ok(());
    }

    let aliases = db::load_aliases(conn).await?;

    // Parse all lines first to catch errors before inserting anything
    let mut expenses = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        let raw_args: Vec<String> = shell_words(line);
        let mut args = Vec::new();
        for arg in &raw_args {
            if let Some(names) = aliases.get(&arg.to_lowercase()) {
                args.extend(names.clone());
            } else {
                args.push(arg.clone());
            }
        }
        match expense::Expense::parse(&args) {
            Ok(exp) => expenses.push(exp),
            Err(e) => {
                anyhow::bail!("Line {}: \"{}\" — {}", i + 1, line, e);
            }
        }
    }

    let total = expenses.len();
    println!("Importing {} expenses...", total);

    db::insert_expenses_batch(conn, &expenses).await?;

    println!("Done: {} recorded.", total);
    Ok(())
}

/// Simple word splitting that respects double/single quotes.
fn shell_words(s: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;

    for c in s.chars() {
        match c {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            ' ' | '\t' if !in_single && !in_double => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}
