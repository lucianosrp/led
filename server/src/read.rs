//! What people see: a group before joining it, and what changed since a device
//! last asked.

use std::collections::BTreeMap;

use anyhow::{Result, anyhow};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::store::{Me, Store, entries};

impl Store {
    /// What someone holding the link may see before joining: the group's name and its people.
    pub fn peek(&self, link: &str) -> Result<Option<Value>> {
        let db = self.db();
        let group = db.query_row("SELECT id, name, emoji, currency FROM groups WHERE token = ?1", [link], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
        });
        let Some((id, name, emoji, currency)) = group.optional()? else { return Ok(None) };
        let members: Vec<Value> =
            members(&db, &id)?.into_iter().filter(|m| !m.gone).map(|m| json!({"id": m.id, "name": m.name, "taken": m.joined})).collect();
        Ok(Some(json!({"group": id, "name": name, "emoji": emoji, "currency": currency, "members": members})))
    }

    /// Every group of this person that changed since what the device has
    /// (`since`: group id to revision), and the ids it should forget.
    pub fn changes(&self, me: &Me, since: &BTreeMap<String, i64>) -> Result<(Vec<Value>, Vec<String>)> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let mine: Vec<(String, String, i64)> = {
            let mut q = tx.prepare(
                "SELECT s.grp, s.member, g.rev FROM seats s JOIN groups g ON g.id = s.grp WHERE s.person = ?1 ORDER BY g.at DESC",
            )?;
            q.query_map([me.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?
        };
        let gone = since.keys().filter(|g| !mine.iter().any(|m| m.0 == **g)).cloned().collect();
        let mut out = Vec::new();
        for (group, member, rev) in &mine {
            let had = since.get(group).copied().unwrap_or(0);
            if had != *rev {
                // a device ahead of us has seen a database we no longer have
                out.push(group_since(&tx, group, member, if had > *rev { 0 } else { had })?);
            }
        }
        Ok((out, gone))
    }
}

struct Member {
    id: String,
    name: String,
    gone: bool,
    /// someone has this seat
    joined: bool,
}

fn members(db: &Connection, group: &str) -> Result<Vec<Member>> {
    let mut q = db.prepare_cached(
        "SELECT id, name, gone, EXISTS(SELECT 1 FROM seats s WHERE s.grp = m.grp AND s.member = m.id) FROM members m WHERE grp = ?1 ORDER BY ord",
    )?;
    let v = q
        .query_map([group], |r| Ok(Member { id: r.get(0)?, name: r.get(1)?, gone: r.get(2)?, joined: r.get(3)? }))?
        .collect::<Result<_, _>>()?;
    Ok(v)
}

/// The group as it is, with the entries that changed after revision `had`.
fn group_since(tx: &Transaction, group: &str, me: &str, had: i64) -> Result<Value> {
    let members: Vec<Value> =
        members(tx, group)?.into_iter().map(|m| json!({"id": m.id, "name": m.name, "gone": m.gone, "joined": m.joined})).collect();
    let changed: Vec<Value> = {
        let mut q =
            tx.prepare_cached("SELECT id, gone, doc FROM entries WHERE grp = ?1 AND rev > ?2 AND (gone = 0 OR ?2 > 0) ORDER BY rev")?;
        let rows = q.query_map(params![group, had], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?, r.get::<_, String>(2)?)))?;
        rows.map(|row| {
            let (id, gone, doc) = row?;
            Ok(if gone { json!({"id": id, "gone": true}) } else { serde_json::from_str(&doc)? })
        })
        .collect::<Result<_>>()?
    };
    let mut net: BTreeMap<String, i64> = BTreeMap::new();
    for (m, v) in entries(tx, group).map_err(|r| anyhow!(r.0))?.iter().flat_map(|e| e.effect()) {
        *net.entry(m).or_default() += v;
    }
    let tricount: Option<Value> = tx
        .query_row("SELECT read, why FROM tricounts WHERE grp = ?1", [group], |r| {
            Ok(json!({"read": r.get::<_, i64>(0)?, "why": r.get::<_, Option<String>>(1)?}))
        })
        .optional()?;
    Ok(tx.query_row("SELECT token, name, emoji, currency, usual, rev, at FROM groups WHERE id = ?1", [group], |r| {
        let usual: Option<Value> = r.get::<_, Option<String>>(4)?.and_then(|u| serde_json::from_str(&u).ok());
        Ok(json!({"id": group, "token": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "emoji": r.get::<_, String>(2)?,
                  "currency": r.get::<_, String>(3)?, "usual": usual, "rev": r.get::<_, i64>(5)?, "at": r.get::<_, i64>(6)?, "me": me,
                  "full": had == 0, "members": members, "net": net, "tricount": tricount, "entries": changed}))
    })?)
}
