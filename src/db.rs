use std::path::PathBuf;

use anyhow::{Context, Result};
use rand::RngCore;
use turso::{Builder, Connection, Database};

use crate::expense::Expense;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS expenses (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    payer TEXT NOT NULL,
    amount REAL NOT NULL,
    currency TEXT NOT NULL,
    label TEXT NOT NULL,
    participants TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
)";

const ALIAS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS aliases (
    alias TEXT PRIMARY KEY NOT NULL,
    names TEXT NOT NULL
)";

fn led_dir() -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME not set")?;
    Ok(PathBuf::from(home).join(".led"))
}

fn ensure_key() -> Result<String> {
    let dir = led_dir()?;
    std::fs::create_dir_all(&dir)?;
    let key_path = dir.join("key");

    if key_path.exists() {
        let key = std::fs::read_to_string(&key_path)?.trim().to_string();
        return Ok(key);
    }

    // Generate a 256-bit key
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    let key = hex::encode(bytes);

    std::fs::write(&key_path, &key)?;

    // Restrict permissions to owner only
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600))?;
    }

    Ok(key)
}

pub async fn init() -> Result<(Database, Connection)> {
    let dir = led_dir()?;
    std::fs::create_dir_all(&dir)?;
    let db_path = dir.join("ledger.db");
    let hex_key = ensure_key()?;

    let db_path_str = db_path.to_str().context("Invalid db path")?;

    let db = Builder::new_local(db_path_str)
        .experimental_encryption(true)
        .with_encryption(turso::EncryptionOpts {
            cipher: "aes256gcm".to_string(),
            hexkey: hex_key,
        })
        .build()
        .await
        .context("Failed to open encrypted database")?;

    let conn = db.connect()?;
    conn.execute(SCHEMA, ()).await?;
    conn.execute(ALIAS_SCHEMA, ()).await?;
    crate::fx::init_fx_table(&conn).await?;

    Ok((db, conn))
}

pub async fn insert_expense(conn: &Connection, expense: &Expense) -> Result<()> {
    let participants_json = serde_json::to_string(&expense.participants)?;
    match &expense.timestamp {
        Some(ts) => {
            conn.execute(
                "INSERT INTO expenses (payer, amount, currency, label, participants, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                turso::params![
                    expense.payer.clone(),
                    expense.amount,
                    expense.currency.clone(),
                    expense.label.clone(),
                    participants_json,
                    ts.clone()
                ],
            )
            .await?;
        }
        None => {
            conn.execute(
                "INSERT INTO expenses (payer, amount, currency, label, participants) VALUES (?1, ?2, ?3, ?4, ?5)",
                turso::params![
                    expense.payer.clone(),
                    expense.amount,
                    expense.currency.clone(),
                    expense.label.clone(),
                    participants_json
                ],
            )
            .await?;
        }
    }
    Ok(())
}

pub async fn insert_expenses_batch(conn: &Connection, expenses: &[Expense]) -> Result<()> {
    conn.execute("BEGIN", ()).await?;
    for expense in expenses {
        if let Err(e) = insert_expense(conn, expense).await {
            conn.execute("ROLLBACK", ()).await?;
            return Err(e);
        }
    }
    conn.execute("COMMIT", ()).await?;
    Ok(())
}

#[derive(Debug)]
pub struct ExpenseRow {
    pub id: i64,
    pub payer: String,
    pub amount: f64,
    pub currency: String,
    pub label: String,
    pub participants_json: String,
    pub created_at: String,
}

pub async fn list_expenses(conn: &Connection) -> Result<Vec<ExpenseRow>> {
    let mut rows = conn
        .query(
            "SELECT id, payer, amount, currency, label, participants, created_at FROM expenses ORDER BY id",
            (),
        )
        .await?;

    let mut expenses = Vec::new();
    while let Some(row) = rows.next().await? {
        expenses.push(ExpenseRow {
            id: row.get(0)?,
            payer: row.get(1)?,
            amount: row.get(2)?,
            currency: row.get(3)?,
            label: row.get(4)?,
            participants_json: row.get(5)?,
            created_at: row.get(6)?,
        });
    }
    Ok(expenses)
}

pub async fn get_expense(conn: &Connection, id: i64) -> Result<Option<ExpenseRow>> {
    let mut rows = conn
        .query(
            "SELECT id, payer, amount, currency, label, participants, created_at FROM expenses WHERE id = ?1",
            turso::params![id],
        )
        .await?;

    match rows.next().await? {
        Some(row) => Ok(Some(ExpenseRow {
            id: row.get(0)?,
            payer: row.get(1)?,
            amount: row.get(2)?,
            currency: row.get(3)?,
            label: row.get(4)?,
            participants_json: row.get(5)?,
            created_at: row.get(6)?,
        })),
        None => Ok(None),
    }
}

pub async fn delete_expense(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM expenses WHERE id = ?1", turso::params![id])
        .await?;
    Ok(())
}

pub async fn delete_by_person(conn: &Connection, name: &str) -> Result<u64> {
    let name_lower = name.to_lowercase();
    let expenses = list_expenses(conn).await?;
    let mut count = 0u64;
    for e in &expenses {
        if e.payer == name_lower {
            delete_expense(conn, e.id).await?;
            count += 1;
            continue;
        }
        // Check if person is a participant
        if let Ok(participants) = serde_json::from_str::<Vec<crate::expense::Participant>>(&e.participants_json)
            && participants.iter().any(|p| p.name == name_lower)
        {
            delete_expense(conn, e.id).await?;
            count += 1;
        }
    }
    Ok(count)
}

pub async fn last_expense(conn: &Connection) -> Result<Option<ExpenseRow>> {
    let mut rows = conn
        .query(
            "SELECT id, payer, amount, currency, label, participants, created_at FROM expenses ORDER BY id DESC LIMIT 1",
            (),
        )
        .await?;

    match rows.next().await? {
        Some(row) => Ok(Some(ExpenseRow {
            id: row.get(0)?,
            payer: row.get(1)?,
            amount: row.get(2)?,
            currency: row.get(3)?,
            label: row.get(4)?,
            participants_json: row.get(5)?,
            created_at: row.get(6)?,
        })),
        None => Ok(None),
    }
}

pub async fn search_expenses(conn: &Connection, term: &str) -> Result<Vec<ExpenseRow>> {
    let pattern = format!("%{}%", term);
    let mut rows = conn
        .query(
            "SELECT id, payer, amount, currency, label, participants, created_at FROM expenses WHERE label LIKE ?1 OR payer LIKE ?1 OR created_at LIKE ?1 ORDER BY id",
            turso::params![pattern],
        )
        .await?;

    let mut expenses = Vec::new();
    while let Some(row) = rows.next().await? {
        expenses.push(ExpenseRow {
            id: row.get(0)?,
            payer: row.get(1)?,
            amount: row.get(2)?,
            currency: row.get(3)?,
            label: row.get(4)?,
            participants_json: row.get(5)?,
            created_at: row.get(6)?,
        });
    }
    Ok(expenses)
}

pub async fn reindex(conn: &Connection) -> Result<u64> {
    let expenses = list_expenses(conn).await?;
    let count = expenses.len() as u64;

    // First pass: shift all IDs to negative to avoid collisions
    for e in &expenses {
        conn.execute(
            "UPDATE expenses SET id = ?1 WHERE id = ?2",
            turso::params![-e.id, e.id],
        )
        .await?;
    }

    // Second pass: assign sequential IDs
    for (i, e) in expenses.iter().enumerate() {
        let new_id = (i + 1) as i64;
        conn.execute(
            "UPDATE expenses SET id = ?1 WHERE id = ?2",
            turso::params![new_id, -e.id],
        )
        .await?;
    }

    // Reset the autoincrement counter
    conn.execute(
        "UPDATE sqlite_sequence SET seq = ?1 WHERE name = 'expenses'",
        turso::params![count as i64],
    )
    .await?;
    Ok(count)
}

// --- Aliases ---

pub async fn set_alias(conn: &Connection, alias: &str, names: &[String]) -> Result<()> {
    let names_str = names.join(" ");
    conn.execute(
        "INSERT OR REPLACE INTO aliases (alias, names) VALUES (?1, ?2)",
        turso::params![alias.to_lowercase(), names_str],
    )
    .await?;
    Ok(())
}

pub async fn remove_alias(conn: &Connection, alias: &str) -> Result<bool> {
    let rows = conn
        .execute(
            "DELETE FROM aliases WHERE alias = ?1",
            turso::params![alias.to_lowercase()],
        )
        .await?;
    Ok(rows > 0)
}

pub async fn list_aliases(conn: &Connection) -> Result<Vec<(String, String)>> {
    let mut rows = conn
        .query("SELECT alias, names FROM aliases ORDER BY alias", ())
        .await?;
    let mut aliases = Vec::new();
    while let Some(row) = rows.next().await? {
        aliases.push((row.get::<String>(0)?, row.get::<String>(1)?));
    }
    Ok(aliases)
}

/// Load all aliases into a HashMap for expansion
pub async fn load_aliases(conn: &Connection) -> Result<std::collections::HashMap<String, Vec<String>>> {
    let aliases = list_aliases(conn).await?;
    let mut map = std::collections::HashMap::new();
    for (alias, names) in aliases {
        map.insert(alias, names.split_whitespace().map(String::from).collect());
    }
    Ok(map)
}
