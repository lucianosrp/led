//! The one database: groups, their people, their entries, and who may see them.
//!
//! A person is a random key (the personal link). Only its hash is stored. A
//! group has its own random token (the link friends open). Having a seat in a
//! group is the only thing that lets a key read or change it.
//!
//! Every change stamps its row with the group's next revision, so a device asks
//! for "what changed since N" and nothing else.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::fx::Fx;
use crate::money::{self, MAX_AMOUNT, Split};

const MAX_GROUPS: i64 = 60;
const MAX_MEMBERS: i64 = 60;
pub(crate) const MAX_ENTRIES: i64 = 10_000;

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The UTC day of a time, as 2026-12-25 (Howard Hinnant's civil_from_days).
pub fn day_of(secs: i64) -> String {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// "2026-12-25 09:27:39..." (UTC) as unix seconds; 0 when it isn't a time.
pub fn secs_of(s: &str) -> i64 {
    let n = |r: std::ops::Range<usize>| s.get(r).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d)) = (n(0..4), n(5..7), n(8..10)) else { return 0 };
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    days * 86_400 + n(11..13).unwrap_or(0) * 3600 + n(14..16).unwrap_or(0) * 60 + n(17..19).unwrap_or(0)
}

pub fn today() -> String {
    day_of(now())
}

/// 128 random bits as 22 characters that are safe in a link.
pub fn token() -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut b = [0u8; 22];
    getrandom::fill(&mut b).expect("the system has no randomness");
    b.iter().map(|x| ABC[usize::from(x & 63)] as char).collect()
}

fn hash(key: &str) -> String {
    Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// An id a device may choose: short, plain characters.
pub(crate) fn is_id(s: &str) -> bool {
    (4..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn is_ccy(s: &str) -> bool {
    s.len() == 3 && s.bytes().all(|b| b.is_ascii_uppercase())
}

pub fn is_day(s: &str) -> bool {
    let b = s.as_bytes();
    let n = |r: std::ops::Range<usize>| s.get(r).and_then(|x| x.parse::<u32>().ok()).unwrap_or(0);
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && (1990..=2100).contains(&n(0..4))
        && (1..=12).contains(&n(5..7))
        && (1..=31).contains(&n(8..10))
}

/// One line of clean text, cut to `max` characters.
pub(crate) fn line(s: &str, max: usize) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    s.trim().chars().take(max).collect::<String>().trim_end().to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// someone paid for the group
    Expense,
    /// someone was paid for the group (a refund)
    Income,
    /// one person gave another money
    Payment,
}

/// What a device sends.
#[derive(Debug, Clone, Deserialize)]
pub struct Draft {
    pub id: String,
    pub kind: Kind,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub note: String,
    pub amount: i64,
    pub currency: String,
    pub date: String,
    pub by: String,
    pub split: Split,
    /// set by hand: how many of the group's currency one of `currency` was
    #[serde(default)]
    pub rate: Option<f64>,
    #[serde(default)]
    pub rate_src: Option<String>,
}

/// What is kept, and sent to everyone in the group.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub amount: i64,
    pub currency: String,
    pub date: String,
    pub by: String,
    pub split: Split,
    pub rate: f64,
    /// same, day, near (the day's rate wasn't there yet), manual
    pub rate_src: String,
    /// in the group's currency
    pub total: i64,
    /// each person's part, in the group's currency
    pub owed: BTreeMap<String, i64>,
    pub added_by: String,
    pub added_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_by: Option<String>,
}

impl Entry {
    /// What the entry does to each person's balance; adds up to zero.
    pub fn effect(&self) -> BTreeMap<String, i64> {
        let sign = if self.kind == Kind::Income { -1 } else { 1 };
        let mut out: BTreeMap<String, i64> = self.owed.iter().map(|(m, v)| (m.clone(), -sign * v)).collect();
        *out.entry(self.by.clone()).or_default() += sign * self.total;
        out
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    NewGroup { group: String, name: String, #[serde(default)] emoji: String, currency: String, me: String, members: Vec<NewMember> },
    PutGroup { group: String, name: String, #[serde(default)] emoji: String, currency: String, #[serde(default)] usual: Option<BTreeMap<String, f64>> },
    PutMember { group: String, member: String, name: String },
    DelMember { group: String, member: String },
    /// this key is that person
    Sit { group: String, member: String },
    PutEntry { group: String, entry: Box<Draft> },
    DelEntry { group: String, entry: String },
    /// the old link stops working
    NewLink { group: String },
    Leave { group: String },
    /// don't read the Tricount this group came from any more
    StopTricount { group: String },
    MyName { name: String },
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewMember {
    pub id: String,
    pub name: String,
}

/// Why something wasn't done, in words for the person who asked.
#[derive(Debug, PartialEq)]
pub struct Refused(pub String);

pub(crate) type Done<T> = std::result::Result<T, Refused>;

pub(crate) fn no<T>(why: &str) -> Done<T> {
    Err(Refused(why.into()))
}

impl From<rusqlite::Error> for Refused {
    fn from(e: rusqlite::Error) -> Self {
        eprintln!("[store] {e}");
        Refused("The server couldn't save this".into())
    }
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

    /// What someone holding the link may see before joining: the group's name and its people.
    pub fn peek(&self, link: &str) -> Option<Value> {
        let db = self.db();
        let (id, name, emoji, currency): (String, String, String, String) = db
            .query_row("SELECT id, name, emoji, currency FROM groups WHERE token = ?1", [link], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()
            .ok()??;
        let mut q = db
            .prepare(
                "SELECT m.id, m.name, EXISTS(SELECT 1 FROM seats s WHERE s.grp = m.grp AND s.member = m.id)
                 FROM members m WHERE m.grp = ?1 AND m.gone = 0 ORDER BY m.ord",
            )
            .ok()?;
        let members: Vec<Value> = q
            .query_map([&id], |r| Ok(json!({"id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "taken": r.get::<_, bool>(2)?})))
            .ok()?
            .flatten()
            .collect();
        Some(json!({"group": id, "name": name, "emoji": emoji, "currency": currency, "members": members}))
    }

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

    // ---- changes ---------------------------------------------------------

    /// Do one thing a device asks for. Rates are fetched before the database is
    /// locked, so a slow source never holds anyone else up.
    pub fn apply(&self, me: &Me, op: &Op) -> Done<()> {
        match op {
            Op::PutEntry { group, entry } => {
                let to = self.currency(me, group)?;
                if is_ccy(&entry.currency) && is_day(&entry.date) && entry.currency != to {
                    self.fx.table(&entry.date);
                }
            }
            Op::PutGroup { group, currency, .. }
                if *currency != self.currency(me, group)? && is_ccy(currency) => {
                    let (days, mut ccys) = self.days(group)?;
                    ccys.extend([currency.clone(), self.currency(me, group)?]);
                    self.fx.tables(&days, &ccys);
                }
            _ => {}
        }
        let mut db = self.db();
        let tx = db.transaction()?;
        self.apply_in(&tx, me, op)?;
        tx.commit()?;
        Ok(())
    }

    fn currency(&self, me: &Me, group: &str) -> Done<String> {
        let db = self.db();
        seat(&db, me.id, group)?;
        Ok(db.query_row("SELECT currency FROM groups WHERE id = ?1", [group], |r| r.get(0))?)
    }

    /// The days and the currencies of a group's entries.
    fn days(&self, group: &str) -> Done<(BTreeSet<String>, BTreeSet<String>)> {
        Ok(entries(&self.db(), group)?.into_iter().map(|e| (e.date, e.currency)).unzip())
    }

    pub(crate) fn apply_in(&self, tx: &Transaction, me: &Me, op: &Op) -> Done<()> {
        match op {
            Op::MyName { name } => {
                let name = line(name, 40);
                if name.is_empty() {
                    return no("A name can't be empty");
                }
                tx.execute("UPDATE people SET name = ?1 WHERE id = ?2", params![name, me.id])?;
            }
            Op::NewGroup { group, name, emoji, currency, me: mine, members } => {
                let there: Option<String> = tx.query_row("SELECT id FROM groups WHERE id = ?1", [group], |r| r.get(0)).optional()?;
                if there.is_some() {
                    // sent twice because the first answer was lost
                    return seat(tx, me.id, group).map(|_| ());
                }
                if !is_id(group) || members.iter().any(|m| !is_id(&m.id)) {
                    return no("The group couldn't be made");
                }
                if !is_ccy(currency) {
                    return no("Choose a currency");
                }
                let n: i64 = tx.query_row("SELECT count(*) FROM seats WHERE person = ?1", [me.id], |r| r.get(0))?;
                if n >= MAX_GROUPS {
                    return no("That's a lot of groups. Leave one first.");
                }
                let name = line(name, 60);
                if name.is_empty() {
                    return no("Give the group a name");
                }
                tx.execute(
                    "INSERT INTO groups(id, token, name, emoji, currency, rev, at) VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
                    params![group, token(), name, line(emoji, 8), currency, now()],
                )?;
                for m in members {
                    add_member(tx, group, &m.id, &m.name)?;
                }
                if !has_member(tx, group, mine)? {
                    return no("Add yourself to the group");
                }
                sit(tx, me.id, group, mine)?;
            }
            Op::PutGroup { group, name, emoji, currency, usual } => {
                seat(tx, me.id, group)?;
                let name = line(name, 60);
                if name.is_empty() {
                    return no("Give the group a name");
                }
                if !is_ccy(currency) {
                    return no("Choose a currency");
                }
                let usual = match usual {
                    Some(u) if !u.is_empty() => {
                        let split = Split { mode: money::Mode::Shares, of: u.clone() };
                        split.weights(0, &order(tx, group)?).map_err(Refused)?;
                        Some(serde_json::to_string(u).unwrap_or_default())
                    }
                    _ => None,
                };
                let was: String = tx.query_row("SELECT currency FROM groups WHERE id = ?1", [group], |r| r.get(0))?;
                tx.execute(
                    "UPDATE groups SET name = ?2, emoji = ?3, currency = ?4, usual = ?5 WHERE id = ?1",
                    params![group, name, line(emoji, 8), currency, usual],
                )?;
                let rev = bump(tx, group)?;
                if was != *currency {
                    for mut e in entries(tx, group)? {
                        // what a bank charged stays what it was, in the new currency
                        let by_hand = e.rate_src == "manual" && e.currency != *currency;
                        match self.fx.rate(&was, currency, &e.date) {
                            Some(r) if by_hand => e.rate *= r.rate,
                            _ => e.rate_src = "day".into(),
                        }
                        self.price(&mut e, currency, &order(tx, group)?, None)?;
                        put(tx, group, &e, rev, me.id)?;
                    }
                }
            }
            Op::PutMember { group, member, name } => {
                seat(tx, me.id, group)?;
                if has_member(tx, group, member)? {
                    let name = line(name, 40);
                    if name.is_empty() {
                        return no("A name can't be empty");
                    }
                    tx.execute("UPDATE members SET name = ?3 WHERE grp = ?1 AND id = ?2", params![group, member, name])?;
                } else {
                    if !is_id(member) {
                        return no("That person couldn't be added");
                    }
                    add_member(tx, group, member, name)?;
                }
                bump(tx, group)?;
            }
            Op::DelMember { group, member } => {
                if seat(tx, me.id, group)? == *member {
                    return no("To remove yourself, leave the group");
                }
                if entries(tx, group)?.iter().any(|e| e.by == *member || e.owed.contains_key(member)) {
                    return no("They are part of an expense, so they have to stay");
                }
                tx.execute("UPDATE members SET gone = 1 WHERE grp = ?1 AND id = ?2", params![group, member])?;
                tx.execute("DELETE FROM seats WHERE grp = ?1 AND member = ?2", params![group, member])?;
                bump(tx, group)?;
            }
            Op::Sit { group, member } => {
                seat(tx, me.id, group)?;
                if !has_member(tx, group, member)? {
                    return no("That person isn't in the group any more");
                }
                sit(tx, me.id, group, member)?;
                bump(tx, group)?;
            }
            Op::PutEntry { group, entry } => {
                let mine = seat(tx, me.id, group)?;
                self.put_entry(tx, me, &mine, group, entry)?;
            }
            Op::DelEntry { group, entry } => {
                seat(tx, me.id, group)?;
                let doc: Option<String> =
                    tx.query_row("SELECT doc FROM entries WHERE grp = ?1 AND id = ?2 AND gone = 0", [group, entry], |r| r.get(0)).optional()?;
                if let Some(doc) = doc {
                    let rev = bump(tx, group)?;
                    tx.execute("UPDATE entries SET gone = 1, rev = ?3 WHERE grp = ?1 AND id = ?2", params![group, entry, rev])?;
                    remember(tx, group, entry, rev, me.id, true, &doc)?;
                }
            }
            Op::NewLink { group } => {
                seat(tx, me.id, group)?;
                tx.execute("UPDATE groups SET token = ?2 WHERE id = ?1", params![group, token()])?;
                bump(tx, group)?;
            }
            Op::StopTricount { group } => {
                seat(tx, me.id, group)?;
                tx.execute("DELETE FROM tricounts WHERE grp = ?1", [group])?;
                bump(tx, group)?;
            }
            Op::Leave { group } => {
                seat(tx, me.id, group)?;
                tx.execute("DELETE FROM seats WHERE person = ?1 AND grp = ?2", params![me.id, group])?;
                let left: i64 = tx.query_row("SELECT count(*) FROM seats WHERE grp = ?1", [group], |r| r.get(0))?;
                if left == 0 {
                    // nobody can see it any more, so nothing of it stays
                    tx.execute("DELETE FROM groups WHERE id = ?1", [group])?;
                }
            }
        }
        Ok(())
    }

    fn put_entry(&self, tx: &Transaction, me: &Me, mine: &str, group: &str, d: &Draft) -> Done<()> {
        if !is_id(&d.id) {
            return no("The entry couldn't be saved");
        }
        if !(1..=MAX_AMOUNT).contains(&d.amount) {
            return no("Enter an amount");
        }
        if !is_ccy(&d.currency) {
            return no("Choose a currency");
        }
        if !is_day(&d.date) {
            return no("Choose a date");
        }
        let order = order(tx, group)?;
        if !order.contains(&d.by) {
            return no("Choose who paid");
        }
        if d.kind == Kind::Payment && (d.split.of.len() != 1 || d.split.of.contains_key(&d.by)) {
            return no("Choose who the payment went to");
        }
        let was: Option<(bool, String)> = tx
            .query_row("SELECT gone, doc FROM entries WHERE grp = ?1 AND id = ?2", [group, &d.id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let was: Option<Entry> = match was {
            Some((_, doc)) => serde_json::from_str(&doc).ok(),
            None => {
                let n: i64 = tx.query_row("SELECT count(*) FROM entries WHERE grp = ?1", [group], |r| r.get(0))?;
                if n >= MAX_ENTRIES {
                    return no("This group is full. Start a new one.");
                }
                None
            }
        };
        let mut e = Entry {
            id: d.id.clone(),
            kind: d.kind,
            title: line(&d.title, 120),
            note: line(&d.note, 500),
            amount: d.amount,
            currency: d.currency.clone(),
            date: d.date.clone(),
            by: d.by.clone(),
            split: d.split.clone(),
            rate: d.rate.unwrap_or(0.0),
            rate_src: if d.rate_src.as_deref() == Some("manual") { "manual".into() } else { "day".into() },
            total: 0,
            owed: BTreeMap::new(),
            added_by: was.as_ref().map_or_else(|| mine.to_string(), |w| w.added_by.clone()),
            added_at: was.as_ref().map_or_else(now, |w| w.added_at),
            changed_by: was.as_ref().map(|_| mine.to_string()),
        };
        let to: String = tx.query_row("SELECT currency FROM groups WHERE id = ?1", [group], |r| r.get(0))?;
        self.price(&mut e, &to, &order, was.as_ref())?;
        let rev = bump(tx, group)?;
        put(tx, group, &e, rev, me.id)
    }

    /// Fill in the rate, the total and each part in the group's currency.
    fn price(&self, e: &mut Entry, to: &str, order: &[String], was: Option<&Entry>) -> Done<()> {
        if e.currency == to {
            (e.rate, e.rate_src) = (1.0, "same".into());
        } else if e.rate_src == "manual" {
            if !(e.rate.is_finite() && e.rate > 0.0 && e.rate < 1e9) {
                return no("Enter the exchange rate");
            }
        } else if let Some(w) = was.filter(|w| w.rate_src == "day" && w.currency == e.currency && w.date == e.date) {
            // a day's rate doesn't move under an entry that only changed its title
            (e.rate, e.rate_src) = (w.rate, w.rate_src.clone());
        } else {
            match self.fx.rate(&e.currency, to, &e.date) {
                Some(r) => (e.rate, e.rate_src) = (r.rate, r.src.into()),
                None => return Err(Refused(format!("There is no exchange rate for {} yet. Enter it by hand.", e.currency))),
            }
        }
        e.total = money::convert(e.amount, e.rate, &e.currency, to);
        e.owed = e.split.parts(e.amount, e.total, order).map_err(Refused)?.into_iter().collect();
        Ok(())
    }

    /// Entries saved while the day's rate couldn't be had get it now.
    pub fn settle_rates(&self) -> Result<usize> {
        let waiting: Vec<(String, String, String)> = {
            let db = self.db();
            let mut q = db.prepare(
                "SELECT e.grp, e.id, json_extract(e.doc, '$.date') FROM entries e WHERE e.gone = 0 AND json_extract(e.doc, '$.rate_src') = 'near' LIMIT 500",
            )?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<std::result::Result<_, _>>()?
        };
        for day in waiting.iter().map(|w| &w.2).collect::<BTreeSet<_>>() {
            self.fx.table(day);
        }
        let mut done = 0;
        for (group, id, _) in waiting {
            let mut db = self.db();
            let tx = db.transaction()?;
            let doc: String = tx.query_row("SELECT doc FROM entries WHERE grp = ?1 AND id = ?2", [&group, &id], |r| r.get(0))?;
            let Ok(mut e) = serde_json::from_str::<Entry>(&doc) else { continue };
            let to: String = tx.query_row("SELECT currency FROM groups WHERE id = ?1", [&group], |r| r.get(0))?;
            let order = order(&tx, &group).unwrap_or_default();
            if self.price(&mut e, &to, &order, None).is_ok() && e.rate_src == "day" {
                let rev = bump(&tx, &group).map_err(|r| anyhow::anyhow!(r.0))?;
                put(&tx, &group, &e, rev, 0).map_err(|r| anyhow::anyhow!(r.0))?;
                tx.commit()?;
                done += 1;
            }
        }
        Ok(done)
    }

    // ---- reading -----------------------------------------------------------

    /// Every group of this person that changed since what the device has
    /// (`since`: group id to revision), and the ids it should forget.
    pub fn changes(&self, me: &Me, since: &BTreeMap<String, i64>) -> Result<(Vec<Value>, Vec<String>)> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let mine: Vec<(String, String)> = {
            let mut q = tx.prepare("SELECT s.grp, s.member FROM seats s JOIN groups g ON g.id = s.grp WHERE s.person = ?1 ORDER BY g.at DESC")?;
            q.query_map([me.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?
        };
        let gone = since.keys().filter(|g| !mine.iter().any(|(id, _)| id == *g)).cloned().collect();
        let mut out = Vec::new();
        for (group, member) in mine {
            let (token, name, emoji, currency, usual, rev, at): (String, String, String, String, Option<String>, i64, i64) = tx.query_row(
                "SELECT token, name, emoji, currency, usual, rev, at FROM groups WHERE id = ?1",
                [&group],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
            )?;
            let had = since.get(&group).copied().unwrap_or(0);
            if had == rev {
                continue;
            }
            // a device ahead of us has seen a database we no longer have
            let had = if had > rev { 0 } else { had };
            let mut q = tx.prepare(
                "SELECT id, name, gone, EXISTS(SELECT 1 FROM seats s WHERE s.grp = m.grp AND s.member = m.id) FROM members m WHERE grp = ?1 ORDER BY ord",
            )?;
            let members: Vec<Value> = q
                .query_map([&group], |r| Ok(json!({"id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "gone": r.get::<_, bool>(2)?, "joined": r.get::<_, bool>(3)?})))?
                .collect::<std::result::Result<_, _>>()?;
            let mut q = tx.prepare("SELECT id, gone, doc FROM entries WHERE grp = ?1 AND rev > ?2 AND (gone = 0 OR ?2 > 0) ORDER BY rev")?;
            let entries: Vec<Value> = q
                .query_map(params![group, had], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?, r.get::<_, String>(2)?)))?
                .flatten()
                .map(|(id, gone, doc)| if gone { json!({"id": id, "gone": true}) } else { serde_json::from_str(&doc).unwrap_or(Value::Null) })
                .collect();
            let mut net: BTreeMap<String, i64> = BTreeMap::new();
            for e in self::entries(&tx, &group).map_err(|r| anyhow::anyhow!(r.0))? {
                for (m, v) in e.effect() {
                    *net.entry(m).or_default() += v;
                }
            }
            let tricount: Option<Value> = tx
                .query_row("SELECT read, why FROM tricounts WHERE grp = ?1", [&group], |r| {
                    Ok(json!({"read": r.get::<_, i64>(0)?, "why": r.get::<_, Option<String>>(1)?}))
                })
                .optional()?;
            let usual: Option<Value> = usual.and_then(|u| serde_json::from_str(&u).ok());
            out.push(json!({"id": group, "token": token, "name": name, "emoji": emoji, "currency": currency, "usual": usual, "rev": rev,
                            "at": at, "me": member, "full": had == 0, "members": members, "net": net, "tricount": tricount, "entries": entries}));
        }
        Ok((out, gone))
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

fn entries(tx: &Connection, group: &str) -> Done<Vec<Entry>> {
    let mut q = tx.prepare("SELECT doc FROM entries WHERE grp = ?1 AND gone = 0")?;
    let v = q.query_map([group], |r| r.get::<_, String>(0))?.flatten().filter_map(|d| serde_json::from_str(&d).ok()).collect();
    Ok(v)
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

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
