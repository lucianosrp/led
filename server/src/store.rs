//! The one database: groups, their people, their entries, and who may see them.
//!
//! A person is a random key (the personal link). Only its hash is stored. A
//! group has its own random token (the link friends open). Having a seat in a
//! group is the only thing that lets a key read or change it.
//!
//! Every change stamps its row with the group's next revision, so a device asks
//! for "what changed since N" and nothing else.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use anyhow::Result;
use led_core::day::now;
use led_core::random::{hex, token};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};

use crate::fx::Fx;
use crate::model::{Done, Entry, MAX_ENTRIES, MAX_MEMBERS, Refused, line, no};

pub(crate) fn hash(key: &str) -> String {
    hex(&Sha256::digest(key.as_bytes()))
}

pub struct Me {
    pub id: i64,
    pub name: String,
}

pub struct Store {
    db: Mutex<Connection>,
    pub fx: Fx,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS people(id INTEGER PRIMARY KEY, hash TEXT NOT NULL UNIQUE, name TEXT NOT NULL, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS groups(id TEXT PRIMARY KEY, token TEXT NOT NULL UNIQUE, name TEXT NOT NULL, emoji TEXT NOT NULL,
  currency TEXT NOT NULL, usual TEXT, rev INTEGER NOT NULL, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS members(grp TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE, id TEXT NOT NULL, name TEXT NOT NULL,
  ord INTEGER NOT NULL, gone INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(grp, id)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS seats(person INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
  grp TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE, member TEXT NOT NULL, PRIMARY KEY(person, grp)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS seats_grp ON seats(grp);
CREATE TABLE IF NOT EXISTS entries(grp TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE, id TEXT NOT NULL, rev INTEGER NOT NULL,
  gone INTEGER NOT NULL DEFAULT 0, doc TEXT NOT NULL, PRIMARY KEY(grp, id)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS entries_rev ON entries(grp, rev);
CREATE INDEX IF NOT EXISTS entries_next ON entries(json_extract(doc, '$.repeat.next')) WHERE json_extract(doc, '$.repeat.next') IS NOT NULL;
CREATE TABLE IF NOT EXISTS history(grp TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE, entry TEXT NOT NULL, rev INTEGER NOT NULL,
  at INTEGER NOT NULL, person INTEGER NOT NULL, gone INTEGER NOT NULL, doc TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS tricounts(grp TEXT PRIMARY KEY REFERENCES groups(id) ON DELETE CASCADE, key TEXT NOT NULL,
  read INTEGER NOT NULL, tried INTEGER NOT NULL, want INTEGER NOT NULL DEFAULT 0, why TEXT) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS tricount_lines(grp TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE, entry TEXT NOT NULL,
  stamp TEXT NOT NULL, PRIMARY KEY(grp, entry)) WITHOUT ROWID;
";

/// A connection set up the way the server uses them.
pub fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "NORMAL")?;
    db.pragma_update(None, "foreign_keys", true)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(db)
}

impl Store {
    pub fn new(db: Connection, fx: Fx) -> Result<Self> {
        db.pragma_update(None, "foreign_keys", true)?;
        db.execute_batch(SCHEMA)?;
        Ok(Self { db: Mutex::new(db), fx })
    }

    pub(crate) fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---- people -------------------------------------------------------

    /// A new person; the key is shown once and never stored.
    pub fn new_person(&self, name: &str) -> Result<(String, i64)> {
        let key = token();
        let db = self.db();
        db.execute("INSERT INTO people(hash, name, at) VALUES (?1, ?2, ?3)", params![hash(&key), line(name, 40), now()])?;
        Ok((key, db.last_insert_rowid()))
    }

    pub fn person(&self, key: &str) -> Option<Me> {
        self.db()
            .query_row("SELECT id, name FROM people WHERE hash = ?1", [hash(key)], |r| Ok(Me { id: r.get(0)?, name: r.get(1)? }))
            .optional()
            .ok()?
    }

    // ---- the group's link ----------------------------------------------

    /// Take a seat with the group's link, as someone listed or as someone new.
    /// A first-time visitor gets a key.
    pub fn join(&self, link: &str, me: Option<Me>, member: Option<&str>, name: Option<&str>) -> Done<(String, Option<String>)> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let group: Option<String> = tx.query_row("SELECT id FROM groups WHERE token = ?1", [link], |r| r.get(0)).optional()?;
        let Some(group) = group else { return no("This link doesn't work any more. Ask for a new one.") };
        let member = match (member, name.map(|n| line(n, 40)).filter(|n| !n.is_empty())) {
            (Some(m), _) => {
                if !has_member(&tx, &group, m)? {
                    return no("That person isn't in the group any more");
                }
                m.to_string()
            }
            (None, Some(name)) => {
                let id = token()[..10].replace(['-', '_'], "x");
                add_member(&tx, &group, &id, &name)?;
                id
            }
            (None, None) => return no("Say who you are"),
        };
        let (person, key) = match me {
            Some(me) => (me.id, None),
            None => {
                let name: String = tx.query_row("SELECT name FROM members WHERE grp = ?1 AND id = ?2", [&group, &member], |r| r.get(0))?;
                let key = token();
                tx.execute("INSERT INTO people(hash, name, at) VALUES (?1, ?2, ?3)", params![hash(&key), name, now()])?;
                (tx.last_insert_rowid(), Some(key))
            }
        };
        sit(&tx, person, &group, &member)?;
        bump(&tx, &group)?;
        tx.commit()?;
        Ok((group, key))
    }
}

/// Which member this person is in the group; refused when they have no seat.
pub(crate) fn seat(db: &Connection, person: i64, group: &str) -> Done<String> {
    let m: Option<String> =
        db.query_row("SELECT member FROM seats WHERE person = ?1 AND grp = ?2", params![person, group], |r| r.get(0)).optional()?;
    m.ok_or_else(|| Refused("You aren't in this group".into()))
}

pub(crate) fn sit(tx: &Transaction, person: i64, group: &str, member: &str) -> Done<()> {
    tx.execute("INSERT OR REPLACE INTO seats(person, grp, member) VALUES (?1, ?2, ?3)", params![person, group, member])?;
    Ok(())
}

pub(crate) fn has_member(tx: &Transaction, group: &str, member: &str) -> Done<bool> {
    Ok(tx.query_row("SELECT EXISTS(SELECT 1 FROM members WHERE grp = ?1 AND id = ?2 AND gone = 0)", [group, member], |r| r.get(0))?)
}

pub(crate) fn add_member(tx: &Transaction, group: &str, id: &str, name: &str) -> Done<()> {
    let name = line(name, 40);
    if name.is_empty() {
        return no("A name can't be empty");
    }
    let (n, next): (i64, i64) =
        tx.query_row("SELECT count(*), coalesce(max(ord), 0) + 1 FROM members WHERE grp = ?1", [group], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if n >= MAX_MEMBERS {
        return no("The group is full");
    }
    tx.execute("INSERT INTO members(grp, id, name, ord) VALUES (?1, ?2, ?3, ?4)", params![group, id, name, next])?;
    Ok(())
}

/// Everyone who is or was in the group, in its order.
pub(crate) fn order(tx: &Connection, group: &str) -> Done<Vec<String>> {
    let mut q = tx.prepare("SELECT id FROM members WHERE grp = ?1 ORDER BY ord")?;
    let v = q.query_map([group], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;
    Ok(v)
}

pub(crate) fn currency_of(db: &Connection, group: &str) -> Done<String> {
    Ok(db.query_row("SELECT currency FROM groups WHERE id = ?1", [group], |r| r.get(0))?)
}

pub(crate) fn entries(tx: &Connection, group: &str) -> Done<Vec<Entry>> {
    let mut q = tx.prepare("SELECT doc FROM entries WHERE grp = ?1 AND gone = 0")?;
    let v = q.query_map([group], |r| r.get::<_, String>(0))?.flatten().filter_map(|d| serde_json::from_str(&d).ok()).collect();
    Ok(v)
}

/// An entry, also one that was deleted: as it was then.
pub(crate) fn entry(tx: &Connection, group: &str, id: &str) -> Done<Option<Entry>> {
    let doc: Option<String> = tx.query_row("SELECT doc FROM entries WHERE grp = ?1 AND id = ?2", [group, id], |r| r.get(0)).optional()?;
    Ok(doc.and_then(|d| serde_json::from_str(&d).ok()))
}

/// An entry that isn't deleted.
pub(crate) fn live(tx: &Connection, group: &str, id: &str) -> Done<Option<Entry>> {
    let gone = tx.query_row("SELECT gone FROM entries WHERE grp = ?1 AND id = ?2", [group, id], |r| r.get(0)).optional()?;
    if gone == Some(false) { entry(tx, group, id) } else { Ok(None) }
}

pub(crate) fn is_full(tx: &Connection, group: &str) -> Done<bool> {
    Ok(tx.query_row("SELECT count(*) FROM entries WHERE grp = ?1", [group], |r| r.get::<_, i64>(0))? >= MAX_ENTRIES)
}

pub(crate) fn bump(tx: &Transaction, group: &str) -> Done<i64> {
    Ok(tx.query_row("UPDATE groups SET rev = rev + 1 WHERE id = ?1 RETURNING rev", [group], |r| r.get(0))?)
}

pub(crate) fn put(tx: &Transaction, group: &str, e: &Entry, rev: i64, person: i64) -> Done<()> {
    let doc = serde_json::to_string(e).map_err(|_| Refused("The entry couldn't be saved".into()))?;
    tx.execute("INSERT OR REPLACE INTO entries(grp, id, rev, gone, doc) VALUES (?1, ?2, ?3, 0, ?4)", params![group, e.id, rev, doc])?;
    remember(tx, group, &e.id, rev, person, false, &doc)
}

/// Keep every version, so a wrong change can be looked up.
pub(crate) fn remember(tx: &Transaction, group: &str, entry: &str, rev: i64, person: i64, gone: bool, doc: &str) -> Done<()> {
    tx.execute(
        "INSERT INTO history(grp, entry, rev, at, person, gone, doc) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![group, entry, rev, now(), person, gone, doc],
    )?;
    Ok(())
}
