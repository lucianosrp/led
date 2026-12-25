//! Groups from the first link to the last person leaving, through the store.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use led_core::money::MAX_AMOUNT;
use led_core::rates::Table;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::fx::Fx;
use crate::model::{Op, Refused};
use crate::store::{Me, Store};

fn table() -> Table {
    [("EUR".into(), 1.0), ("HKD".into(), 8.0), ("JPY".into(), 160.0), ("USD".into(), 1.0)].into()
}

fn store() -> Store {
    let fx = Fx::new(Connection::open_in_memory().unwrap(), Box::new(|_: &str| Ok(table()))).unwrap();
    Store::new(Connection::open_in_memory().unwrap(), fx).unwrap()
}

fn person(s: &Store, name: &str) -> (Me, String) {
    let (key, _) = s.new_person(name).unwrap();
    (s.person(&key).unwrap(), key)
}

fn op(v: Value) -> Op {
    serde_json::from_value(v).unwrap()
}

fn trip(s: &Store, me: &Me) {
    s.apply(
        me,
        &op(json!({"op": "new_group", "group": "trip", "name": " Trip\n", "currency": "HKD", "me": "aaaa",
        "members": [{"id": "aaaa", "name": "Ann"}, {"id": "bbbb", "name": "Bo"}, {"id": "cccc", "name": "Cy"}]})),
    )
    .unwrap();
}

fn dinner(id: &str, amount: i64) -> Value {
    json!({"op": "put_entry", "group": "trip", "entry": {"id": id, "kind": "expense", "title": "Dinner", "amount": amount, "currency": "HKD",
        "date": "2026-01-05", "by": "aaaa", "split": {"mode": "equal", "of": {"aaaa": 1, "bbbb": 1, "cccc": 1}}}})
}

fn one(s: &Store, me: &Me) -> Value {
    s.changes(me, &BTreeMap::new()).unwrap().0.remove(0)
}

#[test]
fn balances_add_up_to_zero_whatever_happens() {
    let s = store();
    let (me, _) = person(&s, "Ann");
    trip(&s, &me);
    s.apply(&me, &op(dinner("e001", 10_000))).unwrap();
    let g = one(&s, &me);
    assert_eq!(g["name"], "Trip");
    assert_eq!(g["net"], json!({"aaaa": 6666, "bbbb": -3333, "cccc": -3333}));

    // yen, by share
    let mut yen = dinner("e002", 3_200);
    yen["entry"]["currency"] = json!("JPY");
    yen["entry"]["by"] = json!("bbbb");
    yen["entry"]["split"] = json!({"mode": "shares", "of": {"aaaa": 2, "bbbb": 1}});
    s.apply(&me, &op(yen)).unwrap();
    let g = one(&s, &me);
    let e = g["entries"].as_array().unwrap().iter().find(|e| e["id"] == "e002").unwrap();
    assert_eq!((e["total"].clone(), e["rate"].clone(), e["rate_src"].clone()), (json!(16_000), json!(0.05), json!("day")));
    assert_eq!(e["owed"], json!({"aaaa": 10_667, "bbbb": 5_333}));

    // Cy pays Ann back, and a refund comes in
    s.apply(
        &me,
        &op(json!({"op": "put_entry", "group": "trip", "entry": {"id": "e003", "kind": "payment", "amount": 3333, "currency": "HKD",
        "date": "2026-01-06", "by": "cccc", "split": {"mode": "equal", "of": {"aaaa": 1}}}})),
    )
    .unwrap();
    let mut back = dinner("e004", 300);
    back["entry"]["kind"] = json!("income");
    s.apply(&me, &op(back)).unwrap();
    let net = one(&s, &me)["net"].clone();
    assert_eq!(net["cccc"], 100, "settled, plus a third of the refund Ann holds");
    assert_eq!(net.as_object().unwrap().values().map(|v| v.as_i64().unwrap()).sum::<i64>(), 0);

    s.apply(&me, &op(json!({"op": "del_entry", "group": "trip", "entry": "e002"}))).unwrap();
    assert_eq!(one(&s, &me)["entries"].as_array().unwrap().len(), 3);
}

#[test]
fn only_a_seat_opens_a_group() {
    let s = store();
    let (ann, _) = person(&s, "Ann");
    let (eve, _) = person(&s, "Eve");
    trip(&s, &ann);
    s.apply(&ann, &op(dinner("e001", 900))).unwrap();
    assert!(s.changes(&eve, &BTreeMap::new()).unwrap().0.is_empty());
    let since: BTreeMap<String, i64> = [("trip".to_string(), 1)].into();
    assert_eq!(s.changes(&eve, &since).unwrap(), (vec![], vec!["trip".to_string()]), "told to forget it, nothing else");
    for v in [
        dinner("e002", 100),
        json!({"op": "del_entry", "group": "trip", "entry": "e001"}),
        json!({"op": "put_group", "group": "trip", "name": "x", "currency": "HKD"}),
        json!({"op": "put_member", "group": "trip", "member": "eeee", "name": "Eve"}),
        json!({"op": "del_member", "group": "trip", "member": "cccc"}),
        json!({"op": "sit", "group": "trip", "member": "bbbb"}),
        json!({"op": "new_link", "group": "trip"}),
        json!({"op": "leave", "group": "trip"}),
        // can't walk in by "making" a group that is there
        json!({"op": "new_group", "group": "trip", "name": "x", "currency": "HKD", "me": "aaaa", "members": [{"id": "aaaa", "name": "Eve"}]}),
    ] {
        assert_eq!(s.apply(&eve, &op(v.clone())), Err(Refused("You aren't in this group".into())), "{v}");
    }
    assert_eq!(s.changes(&ann, &BTreeMap::new()).unwrap().0[0]["entries"].as_array().unwrap().len(), 1);
    assert!(s.person("nope").is_none());
}

#[test]
fn joining_by_link() {
    let s = store();
    let (ann, _) = person(&s, "Ann");
    trip(&s, &ann);
    let link = one(&s, &ann)["token"].as_str().unwrap().to_string();
    assert_eq!(link.len(), 22);
    let peek = s.peek(&link).unwrap().unwrap();
    assert_eq!(peek["members"][0], json!({"id": "aaaa", "name": "Ann", "taken": true}));
    assert!(peek.get("entries").is_none());

    // a visitor takes a listed name and gets a key of their own
    let (group, key) = s.join(&link, None, Some("bbbb"), None).unwrap();
    let bo = s.person(&key.unwrap()).unwrap();
    assert_eq!((group.as_str(), bo.name.as_str()), ("trip", "Bo"));
    assert_eq!(one(&s, &bo)["me"], "bbbb");
    // someone who wasn't listed
    let (_, key) = s.join(&link, None, None, Some(" Dee ")).unwrap();
    let dee = s.person(&key.unwrap()).unwrap();
    assert_eq!(one(&s, &dee)["members"].as_array().unwrap().len(), 4);
    assert!(s.join(&link, None, Some("zzzz"), None).is_err());
    assert!(s.join(&link, None, None, Some("  ")).is_err());

    // a new link shuts the old one, people inside stay
    s.apply(&ann, &op(json!({"op": "new_link", "group": "trip"}))).unwrap();
    assert!(s.peek(&link).unwrap().is_none() && s.join(&link, None, Some("cccc"), None).is_err());
    assert_eq!(one(&s, &bo)["id"], "trip");

    // removing Dee takes their seat too; Bo has a part in something, so stays
    s.apply(&ann, &op(dinner("e001", 900))).unwrap();
    let dee_id = one(&s, &dee)["me"].as_str().unwrap().to_string();
    s.apply(&ann, &op(json!({"op": "del_member", "group": "trip", "member": dee_id}))).unwrap();
    assert!(s.changes(&dee, &BTreeMap::new()).unwrap().0.is_empty());
    assert!(s.apply(&ann, &op(json!({"op": "del_member", "group": "trip", "member": "bbbb"}))).is_err());

    // the last one out: the group is really gone
    s.apply(&bo, &op(json!({"op": "leave", "group": "trip"}))).unwrap();
    s.apply(&ann, &op(json!({"op": "leave", "group": "trip"}))).unwrap();
    let n = |t: &str| s.db().query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!((n("groups"), n("members"), n("entries"), n("history")), (0, 0, 0, 0));
}

#[test]
fn a_device_gets_only_what_changed() {
    let s = store();
    let (ann, _) = person(&s, "Ann");
    trip(&s, &ann);
    s.apply(&ann, &op(dinner("e001", 900))).unwrap();
    let rev = one(&s, &ann)["rev"].as_i64().unwrap();
    let at = |r: i64| s.changes(&ann, &[("trip".to_string(), r)].into()).unwrap().0;
    assert!(at(rev).is_empty(), "nothing new");
    s.apply(&ann, &op(dinner("e002", 600))).unwrap();
    s.apply(&ann, &op(json!({"op": "del_entry", "group": "trip", "entry": "e001"}))).unwrap();
    let g = &at(rev)[0];
    assert_eq!(g["full"], false);
    assert_eq!(g["entries"][0]["id"], "e002");
    assert_eq!(g["entries"][1], json!({"id": "e001", "gone": true}));
    assert_eq!(at(rev + 100)[0]["full"], true, "ahead of a restored server: start over");
    // the same change sent twice is one entry
    s.apply(&ann, &op(dinner("e002", 600))).unwrap();
    assert_eq!(one(&s, &ann)["entries"].as_array().unwrap().len(), 1);
    trip(&s, &ann);
}

#[test]
fn what_is_refused() {
    let s = store();
    let (ann, _) = person(&s, "Ann");
    trip(&s, &ann);
    let with = |f: &dyn Fn(&mut Value)| {
        let mut v = dinner("e001", 900);
        f(&mut v["entry"]);
        s.apply(&ann, &op(v))
    };
    assert!(with(&|e| e["amount"] = json!(0)).is_err());
    assert!(with(&|e| e["amount"] = json!(-5)).is_err());
    assert!(with(&|e| e["amount"] = json!(MAX_AMOUNT + 1)).is_err());
    assert!(with(&|e| e["currency"] = json!("hk$")).is_err());
    assert!(with(&|e| e["date"] = json!("2026-13-01")).is_err());
    assert!(with(&|e| e["by"] = json!("zzzz")).is_err());
    assert!(with(&|e| e["id"] = json!("<b>")).is_err());
    assert!(with(&|e| e["split"]["of"] = json!({})).is_err());
    assert!(with(&|e| e["kind"] = json!("payment")).is_err(), "a payment goes to one other person");
    assert_eq!(with(&|e| e["currency"] = json!("XXX")), Err(Refused("There is no exchange rate for XXX yet. Enter it by hand.".into())));
    assert_eq!(one(&s, &ann)["entries"], json!([]), "nothing half done");
    // by hand it works, and the hand's rate stays
    with(&|e| {
        e["currency"] = json!("XXX");
        e["rate"] = json!(2.0);
        e["rate_src"] = json!("manual");
    })
    .unwrap();
    assert_eq!(one(&s, &ann)["entries"][0]["total"], 1800);
}

#[test]
fn a_new_group_currency_reprices_everything() {
    let s = store();
    let (ann, _) = person(&s, "Ann");
    trip(&s, &ann);
    s.apply(&ann, &op(dinner("e001", 8_000))).unwrap();
    let mut usd = dinner("e002", 100);
    usd["entry"]["currency"] = json!("USD");
    usd["entry"]["rate"] = json!(9.0); // the bank's, not the day's 8
    usd["entry"]["rate_src"] = json!("manual");
    s.apply(&ann, &op(usd)).unwrap();
    s.apply(&ann, &op(json!({"op": "put_group", "group": "trip", "name": "Trip", "emoji": "🏝️", "currency": "JPY", "usual": {"aaaa": 67.75, "bbbb": 32.25}}))).unwrap();
    let g = one(&s, &ann);
    assert_eq!(g["entries"][0]["total"], 1_600);
    assert_eq!((g["entries"][1]["total"].clone(), g["entries"][1]["rate_src"].clone()), (json!(180), json!("manual")));
    s.apply(&ann, &op(json!({"op": "del_entry", "group": "trip", "entry": "e002"}))).unwrap();
    let g = one(&s, &ann);
    assert_eq!(g["usual"], json!({"aaaa": 67.75, "bbbb": 32.25}));
    assert_eq!(g["net"], json!({"aaaa": 1066, "bbbb": -533, "cccc": -533}));
    assert!(
        s.apply(&ann, &op(json!({"op": "put_group", "group": "trip", "name": "Trip", "currency": "JPY", "usual": {"zzzz": 1}}))).is_err()
    );
}

#[test]
fn a_rate_that_was_missing_is_filled_in_later() {
    let up = Arc::new(AtomicBool::new(false));
    let on = up.clone();
    let fx = Fx::new(
        Connection::open_in_memory().unwrap(),
        Box::new(move |day: &str| {
            let mut t = table();
            if day == "2026-01-05" {
                anyhow::ensure!(on.load(Ordering::SeqCst), "down");
                t.insert("JPY".into(), 200.0);
            }
            Ok(t)
        }),
    )
    .unwrap();
    let s = Store::new(Connection::open_in_memory().unwrap(), fx).unwrap();
    let (ann, _) = person(&s, "Ann");
    trip(&s, &ann);
    s.fx.table("2026-01-04");
    let mut yen = dinner("e001", 1_000);
    yen["entry"]["currency"] = json!("JPY");
    s.apply(&ann, &op(yen.clone())).unwrap();
    assert_eq!(
        (one(&s, &ann)["entries"][0]["rate_src"].clone(), one(&s, &ann)["entries"][0]["total"].clone()),
        (json!("near"), json!(5_000))
    );
    assert_eq!(s.settle_rates().unwrap(), 0);
    up.store(true, Ordering::SeqCst);
    assert_eq!(s.settle_rates().unwrap(), 1);
    assert_eq!(
        (one(&s, &ann)["entries"][0]["rate_src"].clone(), one(&s, &ann)["entries"][0]["total"].clone()),
        (json!("day"), json!(4_000))
    );
}

fn rent(date: &str, next: &str) -> Value {
    let mut v = dinner("rent", 30_000);
    v["entry"]["title"] = json!("Rent");
    v["entry"]["date"] = json!(date);
    v["entry"]["repeat"] = json!({"every": "month", "next": next});
    v
}

/// date, amount, when the next one comes, whether it came by itself: the oldest first
fn series(s: &Store, me: &Me) -> Vec<(String, i64, Option<String>, bool)> {
    let of = |e: &Value| {
        let text = |v: &Value| v.as_str().map(str::to_string);
        (text(&e["date"]).unwrap(), e["amount"].as_i64().unwrap(), text(&e["repeat"]["next"]), e["auto"] == true)
    };
    let mut v: Vec<_> = one(s, me)["entries"].as_array().unwrap().iter().map(of).collect();
    v.sort();
    v
}

#[test]
fn the_rent_comes_back() {
    let s = store();
    let (me, _) = person(&s, "Ann");
    trip(&s, &me);
    s.apply(&me, &op(rent("2026-12-31", "2027-01-31"))).unwrap();
    assert_eq!(s.add_due("2027-01-30"), Ok(0));
    assert_eq!(s.add_due("2027-01-31"), Ok(1));
    assert_eq!(s.add_due("2027-01-31"), Ok(0), "once");
    let day = |d: &str| d.to_string();
    assert_eq!(series(&s, &me), [(day("2026-12-31"), 30_000, None, false), (day("2027-01-31"), 30_000, Some(day("2027-02-28")), true)]);
    assert_eq!(one(&s, &me)["net"], json!({"aaaa": 40_000, "bbbb": -20_000, "cccc": -20_000}));

    // the newest one is changed by a page that knows nothing of repeating
    let newest = |s: &Store| {
        let g = one(s, &me);
        g["entries"].as_array().unwrap().iter().find(|e| !e["repeat"].is_null()).cloned().unwrap()
    };
    let mut more = newest(&s);
    more["amount"] = json!(33_000);
    more.as_object_mut().unwrap().remove("repeat");
    s.apply(&me, &op(json!({"op": "put_entry", "group": "trip", "entry": more}))).unwrap();
    // the server was down for a while: all that were missed come, at the new price and each on its own day
    assert_eq!(s.add_due("2027-04-30"), Ok(3));
    let after: Vec<_> = series(&s, &me).into_iter().skip(1).map(|e| (e.0, e.1)).collect();
    assert_eq!(after, ["2027-01-31", "2027-02-28", "2027-03-31", "2027-04-30"].map(|d| (day(d), 33_000)));

    // another date starts from there; deleting the newest ends it, and taking that back goes on
    let mut moved = newest(&s);
    moved["date"] = json!("2027-04-15");
    moved["repeat"]["next"] = json!("2027-05-15");
    s.apply(&me, &op(json!({"op": "put_entry", "group": "trip", "entry": moved}))).unwrap();
    let last = newest(&s);
    assert_eq!((&last["repeat"]["on"], &last["auto"]), (&json!(15), &json!(true)));
    s.apply(&me, &op(json!({"op": "del_entry", "group": "trip", "entry": last["id"]}))).unwrap();
    assert_eq!(s.add_due("2027-06-20"), Ok(0));
    s.apply(&me, &op(json!({"op": "put_entry", "group": "trip", "entry": last}))).unwrap();
    assert_eq!(s.add_due("2027-06-20"), Ok(2));

    // "never"
    let mut end = newest(&s);
    end["repeat"] = Value::Null;
    s.apply(&me, &op(json!({"op": "put_entry", "group": "trip", "entry": end}))).unwrap();
    assert_eq!(s.add_due("2030-01-01"), Ok(0));
    let early = op(rent("2027-01-01", "2027-01-01"));
    assert_eq!(s.apply(&me, &early), Err(Refused("The next one has to be later than this one".into())));
}

#[test]
fn a_device_that_was_offline_doesnt_double_the_rent() {
    let s = store();
    let (me, _) = person(&s, "Ann");
    trip(&s, &me);
    let first = op(rent("2027-01-01", "2027-02-01"));
    s.apply(&me, &first).unwrap();
    assert_eq!(s.add_due("2027-02-01"), Ok(1));
    // it sends the first one as it knew it, still repeating
    s.apply(&me, &first).unwrap();
    assert_eq!(s.add_due("2027-02-01"), Ok(0));
    let next: Vec<_> = series(&s, &me).into_iter().map(|e| e.2).collect();
    assert_eq!(next, [None, Some("2027-03-01".to_string())]);
}

#[test]
fn a_subscription_in_dollars_counts_at_each_days_rate() {
    let fx = Fx::new(
        Connection::open_in_memory().unwrap(),
        Box::new(|day: &str| {
            let hkd = if day < "2026-02-01" { 8.0 } else { 7.5 };
            Ok([("EUR".into(), 1.0), ("HKD".into(), hkd), ("USD".into(), 1.0)].into())
        }),
    );
    let s = Store::new(Connection::open_in_memory().unwrap(), fx.unwrap()).unwrap();
    let (me, _) = person(&s, "Ann");
    trip(&s, &me);
    let mut v = rent("2026-01-05", "2026-02-05");
    v["entry"]["currency"] = json!("USD");
    // what the bank charged for the first one says nothing about the next
    v["entry"]["rate"] = json!(8.2);
    v["entry"]["rate_src"] = json!("manual");
    s.apply(&me, &op(v)).unwrap();
    assert_eq!(s.add_due("2026-02-05"), Ok(1));
    let g = one(&s, &me);
    let mut rates: Vec<_> =
        g["entries"].as_array().unwrap().iter().map(|e| (e["rate"].as_f64().unwrap(), e["total"].as_i64().unwrap())).collect();
    rates.sort_by_key(|r| r.1);
    assert_eq!(rates, [(7.5, 225_000), (8.2, 246_000)]);
}
