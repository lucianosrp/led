//! led: shared expenses from the terminal.

mod balance;
mod expense;
mod files;
mod ledger;
mod rates;
mod status;
mod tricount;

use std::io::{self, Write};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use led_core::is_ccy;
use led_core::tricount::Tricount;

use crate::expense::{Aliases, Expense};
use crate::ledger::Ledger;

const ADD: &str = "led <payer> [people...] <amount> <currency> <label> [date] [time]";

#[derive(Parser)]
#[command(name = "led", version, about = "Shared expenses from the terminal")]
#[command(
    after_help = "To record an expense, just write it:\n  led alice bob 100 USD dinner\n  led alice bob:70% carol:10 100 USD lunch 2026-06-01 12:30"
)]
#[command(arg_required_else_help = true)]
struct Cli {
    /// Don't ask, just do it
    #[arg(short, long, global = true)]
    yes: bool,

    /// Only say what would happen
    #[arg(short = 'n', long, global = true)]
    dry_run: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Who owes whom: balance [currency] [person]
    Balance {
        /// A currency to put everything into, and whose balances to show
        #[arg(num_args = 0..=2)]
        what: Vec<String>,
        /// The fewest payments that settle everything; needs a currency
        #[arg(long)]
        simplify: bool,
        /// Only the last N expenses
        #[arg(long, value_name = "N")]
        last: Option<usize>,
    },
    /// Every expense
    List {
        /// Only the last N expenses
        #[arg(long, value_name = "N")]
        last: Option<usize>,
    },
    /// The ledger at a glance
    Status,
    /// Expenses with this in their label, payer or date
    Search { term: Vec<String> },
    /// One expense, and everyone's part of it
    Show { id: i64 },
    /// Take back the last expense
    Undo,
    /// Remove one expense by its number, or all of a person's
    Rm {
        #[arg(value_name = "ID|PERSON")]
        target: String,
    },
    /// Number the expenses 1, 2, 3... again
    Reidx,
    /// Record every line of a file, or of stdin with "-"
    Import { file: String },
    /// Print every expense as csv, json or led (what import reads)
    Export { format: String },
    /// Exchange rates
    Fx {
        #[command(subcommand)]
        action: Fx,
    },
    /// Read from a Tricount, or write to it
    Tricount {
        #[command(subcommand)]
        action: Trico,
    },
    /// Short names: alias a alice, alias friends bob carol, alias list, alias rm a
    Alias { args: Vec<String> },
    /// An expense
    #[command(external_subcommand)]
    Add(Vec<String>),
}

#[derive(Subcommand)]
enum Fx {
    /// What is here
    Status,
    /// Fetch years of rates: fx pull EURUSD 2021, 2021-2023 or 2021-now
    Pull { pair: String, range: String },
}

#[derive(Subcommand)]
enum Trico {
    /// Record its entries here; those that are here already are left out
    Pull {
        /// The share link, like https://tricount.com/tAbc123Def456
        link: String,
    },
    /// Write expenses there; those that are there already are left out
    Push {
        link: String,
        /// Only this expense
        #[arg(long)]
        id: Option<i64>,
    },
    /// List its entries, with the numbers `rm` wants
    Remote { link: String },
    /// Remove one of its entries
    Rm { link: String, entry: i64 },
}

/// Nothing changes before this said yes.
#[derive(Clone, Copy)]
struct Ask {
    yes: bool,
    dry: bool,
}

impl Ask {
    fn ok(self, what: &str) -> Result<bool> {
        println!("{what}");
        if self.dry {
            println!("\nNothing was changed (dry run).");
            return Ok(false);
        }
        if self.yes {
            return Ok(true);
        }
        print!("\nConfirm? [y/N] ");
        io::stdout().flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        let yes = matches!(answer.trim().to_lowercase().as_str(), "y" | "yes");
        if !yes {
            println!("Cancelled.");
        }
        Ok(yes)
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(e) = run(Cli::parse()).await {
        // `led list | head` isn't a mistake
        if e.downcast_ref::<io::Error>().is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe) {
            return;
        }
        eprintln!("led: {e:#}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> Result<()> {
    let mut ask = Ask { yes: cli.yes, dry: cli.dry_run };
    let ledger = Ledger::open(&ledger::home()?).await?;
    match cli.command {
        Command::Add(args) => add(&ledger, &mut ask, args).await?,
        Command::Balance { what, simplify, last } => balances(&ledger, &what, simplify, last).await?,
        Command::List { last } => print_list(newest(&ledger.all().await?, last))?,
        Command::Status => status::print(&ledger).await?,
        Command::Search { term } => {
            let term = term.join(" ").to_lowercase();
            let all = ledger.all().await?;
            let found: Vec<&Expense> =
                all.iter().filter(|e| e.payer.contains(&term) || e.label.to_lowercase().contains(&term) || e.at.contains(&term)).collect();
            print_list(found.iter().copied())?;
            println!("\n{} found.", found.len());
        }
        Command::Show { id } => {
            let e = one(&ledger, id).await?;
            println!("[{id}] {}", e.summary());
        }
        Command::Undo => match ledger.all().await?.pop() {
            None => println!("Nothing to undo."),
            Some(e) => {
                if ask.ok(&format!("Undo {}", line(&e)))? {
                    ledger.remove(&[e.id]).await?;
                    println!("Undone.");
                }
            }
        },
        Command::Rm { target } => remove(&ledger, ask, &target).await?,
        Command::Reidx => {
            let ids: Vec<i64> = ledger.all().await?.iter().map(|e| e.id).collect();
            let moved = (1i64..).zip(&ids).filter(|(new, old)| new != *old).count();
            if moved == 0 {
                println!("They are numbered 1 to {} already.", ids.len());
            } else if ask.ok(&format!("Give {moved} of {} a new number", count(ids.len(), "expense")))? {
                ledger.renumber(&ids).await?;
                println!("Renumbered.");
            }
        }
        Command::Import { file } => {
            let new = files::read(&file, &ledger.aliases().await?)?;
            if file == "-" && !ask.yes && !ask.dry {
                bail!("reading from stdin leaves nobody to ask: add -y, or -n to only look");
            }
            record(&ledger, ask, &new.iter().collect::<Vec<_>>()).await?;
        }
        Command::Export { format } => io::stdout().write_all(files::export(&ledger.all().await?, &format)?.as_bytes())?,
        Command::Fx { action: Fx::Status } => rates::status(&ledger).await?,
        Command::Fx { action: Fx::Pull { pair, range } } => rates::pull(&ledger, &pair, &range).await?,
        Command::Tricount { action } => sync(&ledger, ask, action).await?,
        Command::Alias { args } => alias(&ledger, ask, &args).await?,
    }
    Ok(())
}

/// "1 expense", "3 entries"
fn count(n: usize, one: &str) -> String {
    match (n, one.strip_suffix('y')) {
        (1, _) => format!("1 {one}"),
        (_, Some(stem)) => format!("{n} {stem}ies"),
        _ => format!("{n} {one}s"),
    }
}

// ---- showing -------------------------------------------------------------------

fn line(e: &Expense) -> String {
    format!("[{}] {} ({})", e.id, e.headline(), e.at)
}

fn newest(all: &[Expense], last: Option<usize>) -> &[Expense] {
    &all[last.map_or(0, |n| all.len().saturating_sub(n))..]
}

fn print_list<'a>(all: impl IntoIterator<Item = &'a Expense>) -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut none = true;
    for e in all {
        none = false;
        writeln!(out, "{}", line(e))?;
    }
    if none {
        writeln!(out, "No expenses.")?;
    }
    out.flush()
}

async fn one(ledger: &Ledger, id: i64) -> Result<Expense> {
    ledger.all().await?.into_iter().find(|e| e.id == id).with_context(|| format!("there is no expense {id}"))
}

/// Everyone a name stands for, if anyone in the ledger is called that.
fn people(name: &str, all: &[Expense], aliases: &Aliases) -> Option<Vec<String>> {
    let name = name.to_lowercase();
    let names = aliases.get(&name).cloned().unwrap_or_else(|| vec![name]);
    all.iter().any(|e| names.iter().any(|n| e.has(n))).then_some(names)
}

async fn balances(ledger: &Ledger, what: &[String], simplify: bool, last: Option<usize>) -> Result<()> {
    let all = ledger.all().await?;
    let aliases = ledger.aliases().await?;
    let (mut ccy, mut who) = (None, None);
    for arg in what {
        // bob is a person before BOB is a currency, unless it is written like one
        let known = if is_ccy(arg) { None } else { people(arg, &all, &aliases) };
        match known {
            Some(names) if who.is_none() => who = Some(names),
            None if ccy.is_none() && is_ccy(&arg.to_uppercase()) => ccy = Some(arg.to_uppercase()),
            Some(_) => bail!("one person at a time"),
            None => bail!("there is nobody called {arg}"),
        }
    }
    if simplify && ccy.is_none() {
        bail!("--simplify needs one currency, like: led balance USD --simplify");
    }
    let mut expenses = newest(&all, last).to_vec();
    if let Some(to) = &ccy {
        let rates = rates::load(ledger, &expenses, to).await?;
        expenses = balance::in_currency(&expenses, to, |e| rates.rate(&e.currency, to, e.day()))?;
    }
    let mut debts = balance::debts(&expenses);
    if simplify {
        debts = balance::simplify(&debts);
    }
    if let Some(names) = who {
        debts.retain(|d| names.contains(&d.from) || names.contains(&d.to));
    }
    for d in &debts {
        println!("{d}");
    }
    if debts.is_empty() {
        println!("All settled up!");
    }
    Ok(())
}

// ---- changing ------------------------------------------------------------------

async fn add(ledger: &Ledger, ask: &mut Ask, mut args: Vec<String>) -> Result<()> {
    // after the first word everything is the expense's, except these
    args.retain(|a| match a.as_str() {
        "-y" | "--yes" => {
            ask.yes = true;
            false
        }
        "-n" | "--dry-run" => {
            ask.dry = true;
            false
        }
        _ => true,
    });
    let e = match Expense::parse(&args, &ledger.aliases().await?) {
        Ok(e) => e,
        Err(why) => bail!("{why:#}\n\nTo record an expense:  {ADD}\nTo see the commands:   led --help"),
    };
    if ask.ok(&e.summary())? {
        ledger.add(&[e]).await?;
        println!("Recorded.");
    }
    Ok(())
}

/// Record many at once.
async fn record(ledger: &Ledger, ask: Ask, new: &[&Expense]) -> Result<()> {
    for e in new {
        println!("{}", files::to_line(e));
    }
    if new.is_empty() {
        println!("There is nothing to record.");
    } else if ask.ok(&format!("\nRecord {}", count(new.len(), "expense")))? {
        ledger.add(&new.iter().map(|e| (*e).clone()).collect::<Vec<_>>()).await?;
        println!("Recorded.");
    }
    Ok(())
}

async fn remove(ledger: &Ledger, ask: Ask, target: &str) -> Result<()> {
    let all = ledger.all().await?;
    let gone: Vec<&Expense> = match target.parse::<i64>() {
        Ok(id) => all.iter().filter(|e| e.id == id).collect(),
        Err(_) => match people(target, &all, &ledger.aliases().await?).as_deref() {
            Some([name]) => all.iter().filter(|e| e.has(name)).collect(),
            Some(_) => bail!("{target} is several people; remove one at a time"),
            None => vec![],
        },
    };
    if gone.is_empty() {
        bail!("there is no expense {}", if target.parse::<i64>().is_ok() { target.to_string() } else { format!("with {target}") });
    }
    print_list(gone.iter().copied())?;
    if ask.ok(&format!("\nRemove {}", if gone.len() == 1 { "it".to_string() } else { format!("all {} of them", gone.len()) }))? {
        ledger.remove(&gone.iter().map(|e| e.id).collect::<Vec<_>>()).await?;
        println!("Removed.");
    }
    Ok(())
}

async fn alias(ledger: &Ledger, ask: Ask, args: &[String]) -> Result<()> {
    match args {
        [] => list_aliases(ledger).await,
        [word] if word == "list" => list_aliases(ledger).await,
        [word, name] if word == "rm" => {
            let name = name.to_lowercase();
            if !ledger.aliases().await?.contains_key(&name) {
                bail!("there is no alias {name}");
            }
            if ask.ok(&format!("Remove the alias {name}"))? {
                ledger.remove_alias(&name).await?;
                println!("Removed.");
            }
            Ok(())
        }
        [name, names @ ..] if !names.is_empty() && name != "rm" => {
            let name = name.to_lowercase();
            let names: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
            for n in names.iter().chain([&name]) {
                if n.contains(':') || n.contains(char::is_whitespace) || n.starts_with(|c: char| c.is_ascii_digit()) {
                    bail!("'{n}' can't be a name: it would be read as an amount or a share");
                }
            }
            if ask.ok(&format!("{name} = {}", names.join(" ")))? {
                ledger.set_alias(&name, &names).await?;
                println!("Saved.");
            }
            Ok(())
        }
        _ => bail!("led alias <short> <names...>, led alias list, or led alias rm <short>"),
    }
}

async fn list_aliases(ledger: &Ledger) -> Result<()> {
    let mut all: Vec<_> = ledger.aliases().await?.into_iter().collect();
    all.sort();
    if all.is_empty() {
        println!("No aliases. Make one: led alias a alice");
    }
    for (alias, names) in all {
        println!("  {alias} = {}", names.join(" "));
    }
    Ok(())
}

async fn sync(ledger: &Ledger, ask: Ask, action: Trico) -> Result<()> {
    let tricount = Tricount::default();
    match action {
        Trico::Pull { link } => {
            let there = tricount::read(&tricount, &link)?;
            let here = ledger.all().await?;
            let new = tricount::missing(there.expenses(), &here);
            let entries = count(there.entries.len(), "entry");
            println!("\"{}\" has {entries}; new here: {}.", there.title, new.len());
            if !new.is_empty() {
                record(ledger, ask, &new).await?;
            }
        }
        Trico::Push { link, id } => {
            let mine = match id {
                Some(id) => vec![one(ledger, id).await?],
                None => ledger.all().await?,
            };
            let there = tricount::read(&tricount, &link)?;
            let mut new = vec![];
            for e in tricount::missing(&mine, there.expenses()) {
                match there.payload(e) {
                    Ok(p) => {
                        println!("  {}", line(e));
                        new.push((e, p));
                    }
                    Err(why) => println!("  {}\n    left out: {why:#}", line(e)),
                }
            }
            if new.is_empty() {
                println!("There is nothing to write to \"{}\".", there.title);
            } else if ask.ok(&format!("\nWrite {} to \"{}\", where everyone sees them", count(new.len(), "new entry"), there.title))? {
                let done = tricount::push(&tricount, &link, &new)?;
                println!("Wrote {done} of {}.", new.len());
            }
        }
        Trico::Remote { link } => {
            let there = tricount::read(&tricount, &link)?;
            println!("\"{}\" ({}), {}", there.title, there.currency, count(there.entries.len(), "entry"));
            for e in &there.entries {
                for x in &e.expenses {
                    println!("  [{}] {} ({})", e.id, x.headline(), x.day());
                }
            }
        }
        Trico::Rm { link, entry } => {
            let there = tricount::read(&tricount, &link)?;
            let e = there.entries.iter().find(|e| e.id == entry).with_context(|| format!("\"{}\" has no entry {entry}", there.title))?;
            let what = e.expenses.iter().map(|x| format!("{} ({})", x.headline(), x.day())).collect::<Vec<_>>().join("\n");
            if ask.ok(&format!("{what}\nRemove it from \"{}\", for everyone", there.title))? {
                tricount::remove(&tricount, &link, entry)?;
                println!("Removed.");
            }
        }
    }
    Ok(())
}
