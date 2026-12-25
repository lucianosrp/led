//! A made-up Tricount, for the tests of everything that reads one.

use serde_json::{Value, json};

fn who(n: &str) -> Value {
    json!({"RegistryMembershipNonUser": {"uuid": format!("0000-{n}"), "alias": {"display_name": n}}})
}

/// One entry the way Tricount writes it: (total, paid), and each one's part.
#[allow(clippy::too_many_arguments)]
pub fn entry(
    n: u32,
    kind: &str,
    by: &str,
    total: (&str, &str),
    paid: (&str, &str),
    parts: &[(&str, &str, &str, Option<u32>)],
    stamp: &str,
) -> Value {
    let cash = |v: &str, c: &str| json!({"value": v, "currency": c});
    json!({"RegistryEntry": {"uuid": format!("e-{n}"), "status": "ACTIVE", "created": "2026-03-02 10:00:00.000000", "updated": stamp,
        "date": if n == 9 { "0000-04-16 00:00:00.000000" } else { "2026-03-01 09:00:00.000000" }, "description": format!("Thing {n}"), "type_transaction": kind,
        "amount": cash(total.0, total.1), "amount_local": cash(paid.0, paid.1), "membership_owned": who(by),
        "allocations": parts.iter().map(|(m, t, l, r)| {
            let mut a = json!({"membership": who(m), "amount": cash(t, total.1), "amount_local": cash(l, paid.1), "type": if r.is_some() { "RATIO" } else { "AMOUNT" }});
            if let Some(r) = r { a["share_ratio"] = json!(r); }
            a
        }).collect::<Vec<_>>()}})
}

pub fn registry(entries: Vec<Value>) -> Value {
    json!({"Response": [{"Registry": {"title": "Flat", "currency": "GBP", "memberships": [who("Ann"), who("Bo")], "all_registry_entry": entries}}]})
}
