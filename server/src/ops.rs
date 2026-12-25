//! Changes: everything a device can ask for, each in one transaction, and what
//! an entry comes to in the group's currency.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use led_core::day::{is_day, now};
use led_core::is_ccy;
use led_core::money::{self, MAX_AMOUNT, Mode, Split};
use led_core::random::token;
use rusqlite::{OptionalExtension, Transaction, params};

use crate::model::{Done, Draft, Entry, Kind, MAX_GROUPS, NewMember, Op, Refused, Repeat, is_id, line, no};
use crate::store::{Me, Store, add_member, bump, currency_of, entries, entry, has_member, is_full, live, order, put, remember, seat, sit};

impl Store {
    /// Do one thing a device asks for. Rates are fetched before the database is
    /// locked, so a slow source never holds anyone else up.
    pub fn apply(&self, me: &Me, op: &Op) -> Done<()> {
        match op {
            Op::PutEntry { group, entry } if is_ccy(&entry.currency) && is_day(&entry.date) => {
                if entry.currency != self.currency(me, group)? {
                    self.fx.table(&entry.date);
                }
            }
            Op::PutGroup { group, currency, .. } if is_ccy(currency) => {
                let was = self.currency(me, group)?;
                if *currency != was {
                    let (days, mut ccys): (BTreeSet<_>, BTreeSet<_>) =
                        entries(&self.db(), group)?.into_iter().map(|e| (e.date, e.currency)).unzip();
                    ccys.extend([currency.clone(), was]);
                    self.fx.tables(&days, &ccys);
                }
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
        currency_of(&db, group)
    }

    pub(crate) fn apply_in(&self, tx: &Transaction, me: &Me, op: &Op) -> Done<()> {
        // making a group and one's own name aside, a change needs a seat in the group
        let (group, mine) = match op {
            Op::MyName { name } => return rename_me(tx, me, name),
            Op::NewGroup { group, name, emoji, currency, me: mine, members } => {
                return new_group(tx, me, group, (name, emoji, currency), mine, members);
            }
            Op::PutGroup { group, .. }
            | Op::PutMember { group, .. }
            | Op::DelMember { group, .. }
            | Op::Sit { group, .. }
            | Op::PutEntry { group, .. }
            | Op::DelEntry { group, .. }
            | Op::NewLink { group }
            | Op::Leave { group }
            | Op::StopTricount { group } => (group.as_str(), seat(tx, me.id, group)?),
        };
        match op {
            Op::MyName { .. } | Op::NewGroup { .. } => Ok(()),
            Op::PutGroup { name, emoji, currency, usual, .. } => self.put_group(tx, me, group, (name, emoji, currency), usual.as_ref()),
            Op::PutMember { member, name, .. } => put_member(tx, group, member, name),
            Op::DelMember { member, .. } if mine == *member => no("To remove yourself, leave the group"),
            Op::DelMember { member, .. } => del_member(tx, group, member),
            Op::Sit { member, .. } => {
                if !has_member(tx, group, member)? {
                    return no("That person isn't in the group any more");
                }
                sit(tx, me.id, group, member)?;
                bump(tx, group).map(drop)
            }
            Op::PutEntry { entry, .. } => self.put_entry(tx, me, &mine, group, entry),
            Op::DelEntry { entry, .. } => del_entry(tx, me, group, entry),
            Op::NewLink { .. } => {
                tx.execute("UPDATE groups SET token = ?2 WHERE id = ?1", params![group, token()])?;
                bump(tx, group).map(drop)
            }
            Op::StopTricount { .. } => {
                tx.execute("DELETE FROM tricounts WHERE grp = ?1", [group])?;
                bump(tx, group).map(drop)
            }
            Op::Leave { .. } => leave(tx, me, group),
        }
    }

    fn put_group(
        &self,
        tx: &Transaction,
        me: &Me,
        group: &str,
        (name, emoji, currency): (&str, &str, &str),
        usual: Option<&BTreeMap<String, f64>>,
    ) -> Done<()> {
        let name = group_name(name, currency)?;
        let order = order(tx, group)?;
        let usual = match usual {
            Some(u) if !u.is_empty() => {
                Split { mode: Mode::Shares, of: u.clone() }.weights(0, &order).map_err(Refused)?;
                Some(serde_json::to_string(u).unwrap_or_default())
            }
            _ => None,
        };
        let was = currency_of(tx, group)?;
        tx.execute(
            "UPDATE groups SET name = ?2, emoji = ?3, currency = ?4, usual = ?5 WHERE id = ?1",
            params![group, name, line(emoji, 8), currency, usual],
        )?;
        let rev = bump(tx, group)?;
        if was == currency {
            return Ok(());
        }
        for mut e in entries(tx, group)? {
            // what a bank charged stays what it was, in the new currency
            let by_hand = e.rate_src == "manual" && e.currency != currency;
            match self.fx.rate(&was, currency, &e.date) {
                Some(r) if by_hand => e.rate *= r.rate,
                _ => e.rate_src = "day".into(),
            }
            self.price(&mut e, currency, &order, None)?;
            put(tx, group, &e, rev, me.id)?;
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
        let was = entry(tx, group, &d.id)?;
        if was.is_none() && is_full(tx, group)? {
            return no("This group is full. Start a new one.");
        }
        let repeat = match &d.repeat {
            None => was.as_ref().and_then(|w| w.repeat.clone()),
            Some(r) => r.as_ref().map(|r| repeating(r, &d.date, was.as_ref())).transpose()?,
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
            repeat,
            auto: was.as_ref().is_some_and(|w| w.auto),
        };
        self.price(&mut e, &currency_of(tx, group)?, &order, was.as_ref())?;
        let rev = bump(tx, group)?;
        put(tx, group, &e, rev, me.id)
    }

    /// Fill in the rate, the total and each part in the group's currency.
    pub(crate) fn price(&self, e: &mut Entry, to: &str, order: &[String], was: Option<&Entry>) -> Done<()> {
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
                "SELECT grp, id, json_extract(doc, '$.date') FROM entries WHERE gone = 0 AND json_extract(doc, '$.rate_src') = 'near' LIMIT 500",
            )?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?
        };
        for day in waiting.iter().map(|w| &w.2).collect::<BTreeSet<_>>() {
            self.fx.table(day);
        }
        let mut done = 0;
        for (group, id, _) in waiting {
            done += usize::from(self.settle_one(&group, &id).map_err(|e| anyhow::anyhow!(e.0))?);
        }
        Ok(done)
    }

    fn settle_one(&self, group: &str, id: &str) -> Done<bool> {
        let mut db = self.db();
        let tx = db.transaction()?;
        // someone may have deleted it since
        let Some(mut e) = live(&tx, group, id)? else { return Ok(false) };
        if self.price(&mut e, &currency_of(&tx, group)?, &order(&tx, group)?, None).is_err() || e.rate_src != "day" {
            return Ok(false);
        }
        let rev = bump(&tx, group)?;
        put(&tx, group, &e, rev, 0)?;
        tx.commit()?;
        Ok(true)
    }
}

/// How an entry of this day repeats, as asked for.
fn repeating(r: &Repeat, date: &str, was: Option<&Entry>) -> Done<Repeat> {
    if !is_day(&r.next) || r.next.as_str() <= date {
        return no("The next one has to be later than this one");
    }
    // the 31st stays the 31st, also while the newest one is of 28 February
    let kept = was.filter(|w| w.date == date).and_then(|w| w.repeat.as_ref()).filter(|w| w.every == r.every);
    let on = kept.map_or_else(|| date[8..].parse().unwrap_or(1), |w| w.on);
    Ok(Repeat { on, ..r.clone() })
}

fn rename_me(tx: &Transaction, me: &Me, name: &str) -> Done<()> {
    let name = line(name, 40);
    if name.is_empty() {
        return no("A name can't be empty");
    }
    tx.execute("UPDATE people SET name = ?1 WHERE id = ?2", params![name, me.id])?;
    Ok(())
}

/// The name as it is kept, when it and the currency will do.
fn group_name(name: &str, currency: &str) -> Done<String> {
    let name = line(name, 60);
    if name.is_empty() {
        return no("Give the group a name");
    }
    if !is_ccy(currency) {
        return no("Choose a currency");
    }
    Ok(name)
}

fn new_group(
    tx: &Transaction,
    me: &Me,
    group: &str,
    (name, emoji, currency): (&str, &str, &str),
    mine: &str,
    members: &[NewMember],
) -> Done<()> {
    let there: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM groups WHERE id = ?1)", [group], |r| r.get(0))?;
    if there {
        // sent twice because the first answer was lost
        return seat(tx, me.id, group).map(drop);
    }
    if !is_id(group) || members.iter().any(|m| !is_id(&m.id)) {
        return no("The group couldn't be made");
    }
    let name = group_name(name, currency)?;
    let n: i64 = tx.query_row("SELECT count(*) FROM seats WHERE person = ?1", [me.id], |r| r.get(0))?;
    if n >= MAX_GROUPS {
        return no("That's a lot of groups. Leave one first.");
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
    sit(tx, me.id, group, mine)
}

fn put_member(tx: &Transaction, group: &str, member: &str, name: &str) -> Done<()> {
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
    bump(tx, group).map(drop)
}

fn del_member(tx: &Transaction, group: &str, member: &str) -> Done<()> {
    if entries(tx, group)?.iter().any(|e| e.by == member || e.owed.contains_key(member)) {
        return no("They are part of an expense, so they have to stay");
    }
    tx.execute("UPDATE members SET gone = 1 WHERE grp = ?1 AND id = ?2", params![group, member])?;
    tx.execute("DELETE FROM seats WHERE grp = ?1 AND member = ?2", params![group, member])?;
    bump(tx, group).map(drop)
}

fn del_entry(tx: &Transaction, me: &Me, group: &str, entry: &str) -> Done<()> {
    let doc: Option<String> =
        tx.query_row("SELECT doc FROM entries WHERE grp = ?1 AND id = ?2 AND gone = 0", [group, entry], |r| r.get(0)).optional()?;
    let Some(doc) = doc else { return Ok(()) };
    let rev = bump(tx, group)?;
    tx.execute("UPDATE entries SET gone = 1, rev = ?3 WHERE grp = ?1 AND id = ?2", params![group, entry, rev])?;
    remember(tx, group, entry, rev, me.id, true, &doc)
}

fn leave(tx: &Transaction, me: &Me, group: &str) -> Done<()> {
    tx.execute("DELETE FROM seats WHERE person = ?1 AND grp = ?2", params![me.id, group])?;
    let left: i64 = tx.query_row("SELECT count(*) FROM seats WHERE grp = ?1", [group], |r| r.get(0))?;
    if left == 0 {
        // nobody can see it any more, so nothing of it stays
        tx.execute("DELETE FROM groups WHERE id = ?1", [group])?;
    }
    Ok(())
}
