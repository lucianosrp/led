//! Entries that come back: the rent, a subscription. When one is due it is
//! added like any other, and the new one carries the series on. So changing the
//! newest changes those that follow, and deleting it ends them.

use led_core::day::{next, now};

use crate::model::{Done, Entry, Repeat};
use crate::store::{Store, bump, currency_of, entry, hash, is_full, live, order, put};

impl Store {
    /// Add everything that is due by this day, also what was missed while the
    /// server was down. Gives how many.
    pub fn add_due(&self, today: &str) -> Done<usize> {
        let mut done = 0;
        for (group, mut id) in self.due(today)? {
            loop {
                match self.follow(&group, &id, today) {
                    Ok(Some(after)) => id = after,
                    Ok(None) => break,
                    // no rate, for example: the others still come, and this one is tried again
                    Err(e) => {
                        eprintln!("[repeat] {}", e.0);
                        break;
                    }
                }
                done += 1;
            }
        }
        Ok(done)
    }

    fn due(&self, today: &str) -> Done<Vec<(String, String)>> {
        let db = self.db();
        let mut q = db.prepare_cached(
            "SELECT grp, id FROM entries WHERE json_extract(doc, '$.repeat.next') IS NOT NULL AND json_extract(doc, '$.repeat.next') <= ?1 AND gone = 0",
        )?;
        let v = q.query_map([today], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        Ok(v)
    }

    /// The one after this entry, if it is due: its id.
    fn follow(&self, group: &str, id: &str, today: &str) -> Done<Option<String>> {
        let to = currency_of(&self.db(), group)?;
        let due = |e: &Entry| e.repeat.clone().filter(|r| r.next.as_str() <= today);
        // the day's rate, while the database isn't locked
        let foreign = live(&self.db(), group, id)?.filter(|e| e.currency != to);
        if let Some(r) = foreign.as_ref().and_then(due) {
            self.fx.table(&r.next);
        }
        let mut db = self.db();
        let tx = db.transaction()?;
        let Some(mut old) = live(&tx, group, id)? else { return Ok(None) };
        let Some(r) = due(&old) else { return Ok(None) };
        if is_full(&tx, group)? {
            return Ok(None);
        }
        // Always the same id for the same one. A device that was offline may
        // send the old entry again as it knew it, still repeating: the next one
        // is there then, or was deleted, and doesn't come twice.
        let after = hash(&format!("{id} {}", r.next))[..20].to_string();
        let isnt_there = entry(&tx, group, &after)?.is_none();
        let rev = bump(&tx, group)?;
        old.repeat = None;
        put(&tx, group, &old, rev, 0)?;
        if isnt_there {
            let mut e = Entry {
                id: after.clone(),
                date: r.next.clone(),
                rate_src: "day".into(),
                added_at: now(),
                changed_by: None,
                repeat: Some(Repeat { next: next(&r.next, r.every, r.on), ..r }),
                auto: true,
                ..old
            };
            self.price(&mut e, &currency_of(&tx, group)?, &order(&tx, group)?, None)?;
            put(&tx, group, &e, rev, 0)?;
        }
        tx.commit()?;
        Ok(isnt_there.then_some(after))
    }
}
