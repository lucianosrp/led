//! The ledger on this computer: one encrypted SQLite file, and its key beside it.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use led_core::random::{bytes, hex};
use led_core::rates::Table;
use turso::{Builder, Connection, EncryptionOpts, Row, params};

use crate::expense::{Aliases, Expense};

const SCHEMA: [&str; 3] = [
    "CREATE TABLE IF NOT EXISTS expenses (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        payer TEXT NOT NULL,
        amount REAL NOT NULL,
        currency TEXT NOT NULL,
        label TEXT NOT NULL,
        participants TEXT NOT NULL,
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    )",
    "CREATE TABLE IF NOT EXISTS aliases (alias TEXT PRIMARY KEY NOT NULL, names TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS fx_rates (
        date TEXT NOT NULL,
        base TEXT NOT NULL,
        quote TEXT NOT NULL,
        rate REAL NOT NULL,
        PRIMARY KEY (date, base, quote)
    )",
];

pub struct Ledger {
    db: Connection,
    pub file: PathBuf,
}

/// `~/.led`
pub fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(std::env::var_os("HOME").context("HOME isn't set")?).join(".led"))
}

/// Something only this user can read, from the first moment on.
fn write_private(path: &Path, text: &str) -> Result<()> {
    let mut how = fs::OpenOptions::new();
    how.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut how, 0o600);
    how.open(path).and_then(|mut f| f.write_all(text.as_bytes())).with_context(|| format!("can't write {}", path.display()))
}

/// The key in the folder; a new folder gets a new one.
fn key(dir: &Path, ledger: &Path) -> Result<String> {
    let path = dir.join("key");
    if path.exists() {
        return Ok(fs::read_to_string(&path)?.trim().to_string());
    }
    if ledger.exists() {
        bail!(
            "{} is gone, and {} can't be read without it. Put the key back, or move the ledger away to start a new one.",
            path.display(),
            ledger.display()
        );
    }
    let key = hex(&bytes::<32>());
    write_private(&path, &key)?;
    Ok(key)
}

/// One led at a time has the ledger; another one waits its turn for a moment.
async fn connect(path: &str, hexkey: String) -> Result<Connection> {
    for tries in 0.. {
        let options = EncryptionOpts { cipher: "aes256gcm".into(), hexkey: hexkey.clone() };
        match Builder::new_local(path).experimental_encryption(true).with_encryption(options).build().await {
            Ok(db) => return Ok(db.connect()?),
            Err(e) if !e.to_string().contains("locked by another process") => return Err(e.into()),
            Err(_) if tries < 30 => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => break,
        }
    }
    bail!("another led is using it")
}

impl Ledger {
    pub async fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir).with_context(|| format!("can't make {}", dir.display()))?;
        #[cfg(unix)]
        fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        let file = dir.join("ledger.db");
        let hexkey = key(dir, &file)?;
        let path = file.to_str().context("the ledger's path isn't text")?;
        let db = connect(path, hexkey).await.with_context(|| format!("can't open {}", file.display()))?;
        for table in SCHEMA {
            db.execute(table, ()).await?;
        }
        Ok(Self { db, file })
    }

    /// All of it, or nothing.
    async fn whole<T>(&self, work: impl AsyncFnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.db.execute("BEGIN", ()).await?;
        let done = work(&self.db).await;
        self.db.execute(if done.is_ok() { "COMMIT" } else { "ROLLBACK" }, ()).await?;
        // into the ledger itself, so what is beside it doesn't outgrow it; if it can't be now, the next one does
        let _ = self.db.pragma_query("wal_checkpoint(TRUNCATE)", |_| Ok(())).await;
        done
    }

    /// What it takes on the disk.
    pub fn size(&self) -> u64 {
        let beside = self.file.with_extension("db-wal");
        [&self.file, &beside].into_iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum()
    }

    // ---- expenses ----------------------------------------------------------

    /// Every expense, in the order they were recorded.
    pub async fn all(&self) -> Result<Vec<Expense>> {
        let mut rows =
            self.db.query("SELECT id, payer, amount, currency, label, participants, created_at FROM expenses ORDER BY id", ()).await?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().await? {
            out.push(expense(&row)?);
        }
        Ok(out)
    }

    pub async fn add(&self, expenses: &[Expense]) -> Result<()> {
        let mut rows = self.db.query("SELECT datetime('now', 'localtime')", ()).await?;
        let now: String = rows.next().await?.context("no time")?.get(0)?;
        drop(rows);
        self.whole(async |db| {
            let mut q = db
                .prepare("INSERT INTO expenses (payer, amount, currency, label, participants, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
                .await?;
            for e in expenses {
                let at = if e.at.is_empty() { now.clone() } else { e.at.clone() };
                let who = serde_json::to_string(&e.participants)?;
                q.execute(params![e.payer.clone(), e.amount, e.currency.clone(), e.label.clone(), who, at]).await?;
                q.reset()?;
            }
            Ok(())
        })
        .await
    }

    pub async fn remove(&self, ids: &[i64]) -> Result<()> {
        self.whole(async |db| {
            for id in ids {
                db.execute("DELETE FROM expenses WHERE id = ?1", params![*id]).await?;
            }
            Ok(())
        })
        .await
    }

    /// Number the expenses 1, 2, 3... again.
    pub async fn renumber(&self, ids: &[i64]) -> Result<()> {
        self.whole(async |db| {
            // in order, and never upwards, so no number is taken twice
            for (new, old) in (1i64..).zip(ids).filter(|(new, old)| new != *old) {
                db.execute("UPDATE expenses SET id = ?1 WHERE id = ?2", params![new, *old]).await?;
            }
            db.execute("UPDATE sqlite_sequence SET seq = ?1 WHERE name = 'expenses'", params![ids.len() as i64]).await?;
            Ok(())
        })
        .await
    }

    // ---- aliases -------------------------------------------------------------

    pub async fn aliases(&self) -> Result<Aliases> {
        let mut rows = self.db.query("SELECT alias, names FROM aliases", ()).await?;
        let mut out = Aliases::new();
        while let Some(row) = rows.next().await? {
            out.insert(row.get(0)?, row.get::<String>(1)?.split_whitespace().map(String::from).collect());
        }
        Ok(out)
    }

    pub async fn set_alias(&self, alias: &str, names: &[String]) -> Result<()> {
        self.db
            .execute("INSERT OR REPLACE INTO aliases (alias, names) VALUES (?1, ?2)", params![alias.to_string(), names.join(" ")])
            .await?;
        Ok(())
    }

    pub async fn remove_alias(&self, alias: &str) -> Result<bool> {
        Ok(self.db.execute("DELETE FROM aliases WHERE alias = ?1", params![alias.to_string()]).await? > 0)
    }

    // ---- rates -----------------------------------------------------------------

    /// How much of each currency a euro bought: currency -> day -> rate.
    pub async fn rates(&self) -> Result<BTreeMap<String, BTreeMap<String, f64>>> {
        let mut rows = self.db.query("SELECT quote, date, rate FROM fx_rates WHERE base = 'EUR'", ()).await?;
        let mut out: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
        while let Some(row) = rows.next().await? {
            out.entry(row.get(0)?).or_default().insert(row.get(1)?, row.get(2)?);
        }
        Ok(out)
    }

    pub async fn add_rates(&self, days: &BTreeMap<String, Table>) -> Result<usize> {
        self.whole(async |db| {
            let mut n = 0;
            let mut q = db.prepare("INSERT OR REPLACE INTO fx_rates (date, base, quote, rate) VALUES (?1, 'EUR', ?2, ?3)").await?;
            for (day, table) in days {
                for (ccy, rate) in table.iter().filter(|x| x.0 != "EUR") {
                    q.execute(params![day.clone(), ccy.clone(), *rate]).await?;
                    q.reset()?;
                    n += 1;
                }
            }
            Ok(n)
        })
        .await
    }
}

fn expense(row: &Row) -> Result<Expense> {
    let id: i64 = row.get(0)?;
    let who: String = row.get(5)?;
    Ok(Expense {
        id,
        payer: row.get(1)?,
        // a whole number may come back as an integer
        amount: row.get::<f64>(2).or_else(|_| row.get::<i64>(2).map(|v| v as f64))?,
        currency: row.get(3)?,
        label: row.get(4)?,
        participants: serde_json::from_str(&who).with_context(|| format!("expense {id} has people that can't be read"))?,
        at: row.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expense::tests::parse;

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn dir() -> Dir {
        Dir(std::env::temp_dir().join(format!("led-test-{}", hex(&bytes::<6>()))))
    }

    #[tokio::test]
    async fn a_ledger_keeps_what_it_is_given() {
        let d = dir();
        let l = Ledger::open(&d.0).await.unwrap();
        let some: Vec<Expense> = ["ann bob 100 USD a 2026-01-02", "bob ann:25% 9.99 EUR b 2026-01-03 10:00", "ann bob:3 7 GBP c"]
            .iter()
            .map(|s| parse(s).unwrap())
            .collect();
        l.add(&some).await.unwrap();
        l.add(&[parse("cy ann 5 USD d 2026-01-04").unwrap()]).await.unwrap();
        drop(l);

        let l = Ledger::open(&d.0).await.unwrap();
        let all = l.all().await.unwrap();
        assert_eq!(all.iter().map(|e| e.id).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!((&all[1].participants, all[1].amount, all[1].at.as_str()), (&some[1].participants, 9.99, "2026-01-03 10:00"));
        assert_eq!(all[2].at.len(), 19, "recorded now");

        l.remove(&[1, 3]).await.unwrap();
        let left: Vec<i64> = l.all().await.unwrap().iter().map(|e| e.id).collect();
        assert_eq!(left, [2, 4]);
        l.renumber(&left).await.unwrap();
        l.add(&[parse("cy ann 5 USD e").unwrap()]).await.unwrap();
        let all = l.all().await.unwrap();
        assert_eq!(all.iter().map(|e| (e.id, e.label.as_str())).collect::<Vec<_>>(), [(1, "b"), (2, "d"), (3, "e")]);
    }

    #[tokio::test]
    async fn aliases_and_rates_are_kept() {
        let d = dir();
        let l = Ledger::open(&d.0).await.unwrap();
        l.set_alias("us", &["ann".into(), "bob".into()]).await.unwrap();
        l.set_alias("us", &["ann".into(), "cy".into()]).await.unwrap();
        assert_eq!(l.aliases().await.unwrap()["us"], ["ann", "cy"]);
        assert!(l.remove_alias("us").await.unwrap() && !l.remove_alias("us").await.unwrap());
        let day: Table = [("EUR".to_string(), 1.0), ("HKD".to_string(), 9.0)].into();
        assert_eq!(l.add_rates(&[("2026-01-02".to_string(), day)].into()).await.unwrap(), 1);
        assert_eq!(l.rates().await.unwrap()["HKD"]["2026-01-02"], 9.0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_key_is_private_and_never_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir();
        drop(Ledger::open(&d.0).await.unwrap());
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&d.0), mode(&d.0.join("key"))), (0o700, 0o600));
        fs::remove_file(d.0.join("key")).unwrap();
        assert!(Ledger::open(&d.0).await.err().unwrap().to_string().contains("can't be read without it"));
        assert!(!d.0.join("key").exists());
    }
}
