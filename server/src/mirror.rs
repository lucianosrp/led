//! A group that came from a Tricount: made from it once, then kept up to date
//! with it until someone says stop. What is added in led stays in led.

use std::collections::{BTreeMap, BTreeSet};

use led_core::day::now;
use led_core::money::{Mode, Split, allocate, convert, digits};
use led_core::tricount::{Book, Line};
use rusqlite::{Transaction, params};

use crate::model::{Done, Entry, MAX_ENTRIES, NewMember, Op, Refused, is_id, line, no};
use crate::store::{Me, Store, add_member, bump, currency_of, live, order, put, remember, seat};

/// Someone looking at the group has it read again after this long.
const EVERY: i64 = 3 * 3600;

#[derive(Debug, Default, PartialEq)]
pub struct Changed {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

impl Store {
    /// Make a group of a Tricount. `mine` is who this person is in it.
    pub fn adopt(&self, me: &Me, group: &str, key: &str, mine: &str, book: &Book) -> Done<Changed> {
        if !is_id(group) {
            return no("The group couldn't be made");
        }
        self.have_rates(&book.currency, book);
        let members = book.people.iter().map(|(id, name)| NewMember { id: id.clone(), name: name.clone() }).collect();
        let new = Op::NewGroup {
            group: group.into(),
            name: book.title.clone(),
            emoji: String::new(),
            currency: book.currency.clone(),
            me: mine.into(),
            members,
        };
        let mut db = self.db();
        let tx = db.transaction()?;
        self.apply_in(&tx, me, &new)?;
        tx.execute("INSERT OR REPLACE INTO tricounts(grp, key, read, tried) VALUES (?1, ?2, ?3, ?3)", params![group, key, now()])?;
        let done = self.mirror_in(&tx, group, me.id, book)?;
        tx.commit()?;
        Ok(done)
    }

    /// Bring a group in line with its Tricount: only entries that are new,
    /// changed or gone there move here.
    pub fn mirror(&self, group: &str, book: &Book) -> Done<Changed> {
        let currency = currency_of(&self.db(), group)?;
        self.have_rates(&currency, book);
        let mut db = self.db();
        let tx = db.transaction()?;
        let done = self.mirror_in(&tx, group, 0, book)?;
        tx.commit()?;
        Ok(done)
    }

    /// The rates the entries need that Tricount didn't convert itself.
    fn have_rates(&self, to: &str, book: &Book) {
        let need: Vec<&Line> = book.lines.iter().filter(|l| l.currency != to && l.total_currency != to).collect();
        let days: BTreeSet<String> = need.iter().map(|l| l.date.clone()).collect();
        let ccys: BTreeSet<String> = need.iter().map(|l| l.total_currency.clone()).chain([to.to_string()]).collect();
        self.fx.tables(&days, &ccys);
    }

    fn mirror_in(&self, tx: &Transaction, group: &str, person: i64, book: &Book) -> Done<Changed> {
        let mut known: BTreeMap<String, String> = {
            let mut q = tx.prepare("SELECT entry, stamp FROM tricount_lines WHERE grp = ?1")?;
            q.query_map([group], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?
        };
        if book.lines.is_empty() && !known.is_empty() {
            return no("Tricount gave an empty list, so nothing was changed");
        }
        if book.lines.len() as i64 > MAX_ENTRIES {
            return no("This Tricount is too long for one group");
        }
        let there = order(tx, group)?;
        for (id, name) in book.people.iter().filter(|p| !there.contains(&p.0)) {
            add_member(tx, group, id, name)?;
        }
        let to = currency_of(tx, group)?;
        let mut done = Changed::default();
        // one step for the whole read
        let mut rev = 0;
        let mut step = || -> Done<i64> {
            if rev == 0 {
                rev = bump(tx, group)?;
            }
            Ok(rev)
        };
        for l in &book.lines {
            let was = known.remove(&l.id);
            if was.as_ref() == Some(&l.stamp) {
                continue;
            }
            let mut e = self.entry(l, &to)?;
            // Tricount knows nothing of what was set to repeat here
            e.repeat = live(tx, group, &l.id)?.and_then(|w| w.repeat);
            put(tx, group, &e, step()?, person)?;
            tx.execute("INSERT OR REPLACE INTO tricount_lines(grp, entry, stamp) VALUES (?1, ?2, ?3)", params![group, l.id, l.stamp])?;
            *(if was.is_some() { &mut done.changed } else { &mut done.added }) += 1;
        }
        for id in known.keys() {
            let rev = step()?;
            let doc: String = tx.query_row("SELECT doc FROM entries WHERE grp = ?1 AND id = ?2", [group, id], |r| r.get(0))?;
            tx.execute("UPDATE entries SET gone = 1, rev = ?3 WHERE grp = ?1 AND id = ?2", params![group, id, rev])?;
            tx.execute("DELETE FROM tricount_lines WHERE grp = ?1 AND entry = ?2", [group, id])?;
            remember(tx, group, id, rev, person, true, &doc)?;
            done.removed += 1;
        }
        Ok(done)
    }

    /// The entry as led keeps it. What Tricount counted, to the cent, when it
    /// counted in the group's currency; else converted at the day's rate.
    fn entry(&self, l: &Line, to: &str) -> Done<Entry> {
        let (total, rate, src) = if l.currency == to {
            (l.amount, 1.0, "same")
        } else if l.total_currency == to {
            // their rate, as if typed by hand
            (l.total, ratio(l.total, l.amount, to, &l.currency), "manual")
        } else {
            let Some(r) = self.fx.rate(&l.total_currency, to, &l.date) else {
                return Err(Refused(format!("There is no exchange rate for {} yet. Try again later.", l.total_currency)));
            };
            let total = convert(l.total, r.rate, &l.total_currency, to);
            if l.total_currency == l.currency { (total, r.rate, r.src) } else { (total, ratio(total, l.amount, to, &l.currency), "manual") }
        };
        let theirs = l.total_currency == to && l.total == total && l.parts.iter().map(|p| p.total).sum::<i64>() == total;
        let weights: Vec<i64> = l.parts.iter().map(|p| if p.total > 0 { p.total } else { p.amount }).collect();
        let parts = if theirs { l.parts.iter().map(|p| p.total).collect() } else { allocate(total, &weights) };
        Ok(Entry {
            id: l.id.clone(),
            kind: l.kind,
            title: line(&l.title, 120),
            note: String::new(),
            amount: l.amount,
            currency: l.currency.clone(),
            date: l.date.clone(),
            by: l.by.clone(),
            split: split(l),
            rate,
            rate_src: src.into(),
            total,
            owed: l.parts.iter().map(|p| p.who.clone()).zip(parts).collect(),
            added_by: l.by.clone(),
            added_at: l.at,
            changed_by: None,
            repeat: None,
            auto: false,
        })
    }

    // ---- when to read again ----------------------------------------------

    /// This person is looking: their Tricounts not read for a while are wanted.
    pub fn want_tricounts(&self, person: i64) {
        let _ = self.db().execute(
            "UPDATE tricounts SET want = 1 WHERE want = 0 AND tried < ?2 AND grp IN (SELECT grp FROM seats WHERE person = ?1)",
            [person, now() - EVERY],
        );
    }

    /// The groups to read now, and their Tricounts' keys.
    pub fn wanted_tricounts(&self) -> Vec<(String, String)> {
        let db = self.db();
        let Ok(mut q) = db.prepare_cached("SELECT grp, key FROM tricounts WHERE want = 1") else { return vec![] };
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|r| r.flatten().collect()).unwrap_or_default()
    }

    /// The key of the Tricount a group of this person came from.
    pub fn tricount_of(&self, me: &Me, group: &str) -> Done<String> {
        let db = self.db();
        seat(&db, me.id, group)?;
        db.query_row("SELECT key FROM tricounts WHERE grp = ?1", [group], |r| r.get(0))
            .or_else(|_| no("This group isn't connected to a Tricount"))
    }

    /// Note how a read went. The group's devices hear of it only when it
    /// starts or stops failing.
    pub fn read_tricount(&self, group: &str, why: Option<&str>) -> Done<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let was: Option<String> = tx.query_row("SELECT why FROM tricounts WHERE grp = ?1", [group], |r| r.get(0))?;
        tx.execute(
            "UPDATE tricounts SET want = 0, tried = ?2, read = CASE WHEN ?3 IS NULL THEN ?2 ELSE read END, why = ?3 WHERE grp = ?1",
            params![group, now(), why],
        )?;
        if was.is_some() != why.is_some() {
            bump(&tx, group)?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// How many `to` one `from` was.
fn ratio(total: i64, amount: i64, to: &str, from: &str) -> f64 {
    let unit = |c: &str| 10f64.powi(digits(c) as i32);
    (total as f64 / unit(to)) / (amount as f64 / unit(from))
}

/// How it was split, so that it can be changed here later.
fn split(l: &Line) -> Split {
    let shares: Option<Vec<f64>> = l.parts.iter().map(|p| p.shares.filter(|s| *s > 0.0)).collect();
    let of = |v: Vec<f64>| l.parts.iter().map(|p| p.who.clone()).zip(v).collect();
    match shares {
        Some(s) if s.iter().all(|x| *x == s[0]) => Split { mode: Mode::Equal, of: of(vec![1.0; s.len()]) },
        Some(s) => Split { mode: Mode::Shares, of: of(s) },
        None => {
            // each typed or rounded on its own: the biggest part takes the odd cent
            let mut v: Vec<i64> = l.parts.iter().map(|p| p.amount).collect();
            let off = l.amount - v.iter().sum::<i64>();
            if let Some(m) = v.iter_mut().max() {
                *m = (*m + off).max(0);
            }
            if v.iter().sum::<i64>() == l.amount {
                Split { mode: Mode::Exact, of: of(v.into_iter().map(|x| x as f64).collect()) }
            } else {
                Split { mode: Mode::Exact, of: of(allocate(l.amount, &v).into_iter().map(|x| x as f64).collect()) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::Fx;
    use led_core::fixtures::{entry, registry};
    use led_core::tricount::book;
    use rusqlite::Connection;
    use serde_json::{Value, json};

    fn store() -> (Store, Me) {
        let fx = Fx::new(
            Connection::open_in_memory().unwrap(),
            Box::new(|_: &str| Ok([("EUR".into(), 1.0), ("GBP".into(), 0.8), ("HKD".into(), 8.0)].into())),
        )
        .unwrap();
        let s = Store::new(Connection::open_in_memory().unwrap(), fx).unwrap();
        let (key, _) = s.new_person("Ann").unwrap();
        let me = s.person(&key).unwrap();
        (s, me)
    }

    fn now_of(s: &Store, me: &Me) -> Value {
        s.changes(me, &BTreeMap::new()).unwrap().0.remove(0)
    }

    fn some() -> Vec<Value> {
        vec![
            // 33.33 split in two: Tricount gave Bo the odd cent
            entry(
                1,
                "NORMAL",
                "Ann",
                ("-33.33", "GBP"),
                ("-33.33", "GBP"),
                &[("Ann", "-16.66", "-16.66", Some(1)), ("Bo", "-16.67", "-16.67", Some(1))],
                "a",
            ),
            // paid in dollars, counted in pounds
            entry(
                2,
                "NORMAL",
                "Bo",
                ("-10.01", "GBP"),
                ("-100.00", "HKD"),
                &[("Ann", "-5.00", "-50.00", Some(1)), ("Bo", "-5.01", "-50.00", Some(1))],
                "a",
            ),
            // counted in euros although the Tricount is in pounds
            entry(3, "NORMAL", "Ann", ("-20.00", "EUR"), ("-20.00", "EUR"), &[("Bo", "-20.00", "-20.00", None)], "a"),
            entry(
                4,
                "BALANCE",
                "Bo",
                ("3.00", "GBP"),
                ("3.00", "GBP"),
                &[("Ann", "3.00", "3.00", None), ("Bo", "0.00", "0.00", None)],
                "a",
            ),
            entry(
                5,
                "INCOME",
                "Ann",
                ("4.00", "GBP"),
                ("4.00", "GBP"),
                &[("Ann", "1.00", "1.00", Some(1)), ("Bo", "3.00", "3.00", Some(3))],
                "a",
            ),
            entry(
                6,
                "NORMAL",
                "Ann",
                ("-9.00", "GBP"),
                ("-90.01", "HKD"),
                &[("Ann", "-4.00", "-40.00", None), ("Bo", "-5.00", "-50.00", None)],
                "a",
            ),
        ]
    }

    #[test]
    fn a_tricount_becomes_a_group_to_the_cent() {
        let (s, me) = store();
        let b = book(&registry(some())).unwrap();
        assert_eq!(s.adopt(&me, "flat", "tkey", "m0000Ann", &b).unwrap(), Changed { added: 6, ..Default::default() });
        let g = now_of(&s, &me);
        // +16.67 -5.00 +16.00 (20 euros) -3.00 (Bo paid it back) -3.00 +5.00
        assert_eq!(g["net"], json!({"m0000Ann": 2667, "m0000Bo": -2667}));
        assert_eq!(
            (g["name"].clone(), g["currency"].clone(), g["me"].clone(), g["tricount"]["why"].clone()),
            (json!("Flat"), json!("GBP"), json!("m0000Ann"), Value::Null)
        );
        let e = |n: u32| g["entries"].as_array().unwrap().iter().find(|e| e["title"] == format!("Thing {n}")).unwrap().clone();
        assert_eq!(
            (e(2)["amount"].clone(), e(2)["currency"].clone(), e(2)["total"].clone(), e(2)["rate_src"].clone()),
            (json!(10_000), json!("HKD"), json!(1001), json!("manual"))
        );
        assert_eq!(convert(10_000, e(2)["rate"].as_f64().unwrap(), "HKD", "GBP"), 1001, "its rate gives the same total again");
        assert_eq!((e(3)["total"].clone(), e(3)["rate_src"].clone()), (json!(1600), json!("day")));
        assert_eq!(e(4)["split"]["of"], json!({"m0000Ann": 3.0 * 100.0}));
        assert_eq!(e(5)["split"], json!({"mode": "shares", "of": {"m0000Ann": 1.0, "m0000Bo": 3.0}}));
        assert_eq!(e(6)["split"], json!({"mode": "exact", "of": {"m0000Ann": 4000.0, "m0000Bo": 5001.0}}));
        assert_eq!(e(1)["added_at"], 1_772_445_600);
    }

    #[test]
    fn only_what_moved_there_moves_here() {
        let (s, me) = store();
        s.adopt(&me, "flat", "tkey", "m0000Ann", &book(&registry(some())).unwrap()).unwrap();
        let rev = now_of(&s, &me)["rev"].clone();
        assert_eq!(s.mirror("flat", &book(&registry(some())).unwrap()).unwrap(), Changed::default());
        assert_eq!(now_of(&s, &me)["rev"], rev, "nothing new: no device hears of it");

        // ours stays, whatever happens there
        let ours = json!({"op": "put_entry", "group": "flat", "entry": {"id": "ours", "kind": "expense", "title": "Ours", "amount": 200, "currency": "GBP",
            "date": "2026-03-05", "by": "m0000Ann", "split": {"mode": "equal", "of": {"m0000Bo": 1}}}});
        s.apply(&me, &serde_json::from_value(ours).unwrap()).unwrap();
        // and so does that one of theirs repeats here, when they change it
        let sql = "UPDATE entries SET doc = json_set(doc, '$.repeat', json('{\"every\":\"month\",\"next\":\"2099-01-01\"}')) WHERE json_extract(doc, '$.amount') = 3333";
        assert_eq!(s.db().execute(sql, []).unwrap(), 1);
        let mut next = some();
        next.remove(3);
        next[0] = entry(1, "NORMAL", "Ann", ("-40.00", "GBP"), ("-40.00", "GBP"), &[("Bo", "-40.00", "-40.00", Some(1))], "b");
        next.push(entry(7, "NORMAL", "Cy", ("-1.00", "GBP"), ("-1.00", "GBP"), &[("Bo", "-1.00", "-1.00", Some(1))], "a"));
        assert_eq!(s.mirror("flat", &book(&registry(next)).unwrap()).unwrap(), Changed { added: 1, changed: 1, removed: 1 });
        let g = now_of(&s, &me);
        assert_eq!(g["entries"].as_array().unwrap().len(), 7);
        let theirs = g["entries"].as_array().unwrap().iter().find(|e| !e["repeat"].is_null()).unwrap();
        assert_eq!((&theirs["amount"], &theirs["repeat"]["next"]), (&json!(4000), &json!("2099-01-01")));
        assert_eq!(g["members"].as_array().unwrap().len(), 3, "someone new came along");
        assert_eq!(g["net"]["m0000Ann"], 2667 - 1667 + 4000 + 300 + 200);

        assert!(s.mirror("flat", &book(&registry(vec![])).unwrap()).is_err(), "an empty answer deletes nothing");
    }

    #[test]
    fn it_is_read_again_when_someone_looks_and_says_when_it_fails() {
        let (s, me) = store();
        s.adopt(&me, "flat", "tkey", "m0000Ann", &book(&registry(some())).unwrap()).unwrap();
        s.want_tricounts(me.id);
        assert!(s.wanted_tricounts().is_empty(), "read a moment ago");
        s.db().execute("UPDATE tricounts SET tried = tried - 20000", []).unwrap();
        s.want_tricounts(me.id + 1);
        assert!(s.wanted_tricounts().is_empty(), "a stranger's look doesn't count");
        s.want_tricounts(me.id);
        assert_eq!(s.wanted_tricounts(), vec![("flat".to_string(), "tkey".to_string())]);
        let rev = |s: &Store| now_of(s, &me)["rev"].as_i64().unwrap();
        let before = rev(&s);
        s.read_tricount("flat", Some("update your app")).unwrap();
        s.read_tricount("flat", Some("update your app")).unwrap();
        assert_eq!((rev(&s), now_of(&s, &me)["tricount"]["why"].clone()), (before + 1, json!("update your app")));
        assert!(s.wanted_tricounts().is_empty());
        s.apply(&me, &serde_json::from_value(json!({"op": "stop_tricount", "group": "flat"})).unwrap()).unwrap();
        assert!(now_of(&s, &me)["tricount"].is_null());
        assert!(s.tricount_of(&me, "flat").is_err());
    }
}
