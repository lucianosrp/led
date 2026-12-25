//! What an entry is, what a device can ask for (`Op`), and what is refused.

use std::collections::BTreeMap;

use led_core::day::Every;
use led_core::money::Split;
pub use led_core::tricount::Kind;
use serde::{Deserialize, Deserializer, Serialize};

pub const MAX_GROUPS: i64 = 60;
pub const MAX_MEMBERS: i64 = 60;
pub const MAX_ENTRIES: i64 = 10_000;

/// An id a device may choose: short, plain characters.
pub fn is_id(s: &str) -> bool {
    (4..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// One line of clean text, cut to `max` characters.
pub fn line(s: &str, max: usize) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    s.trim().chars().take(max).collect::<String>().trim_end().to_string()
}

/// An entry that comes back. The newest of its series carries this.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Repeat {
    pub every: Every,
    /// the day the next one is added
    pub next: String,
    /// the day of the month it is meant for: [`led_core::day::next`]
    #[serde(default)]
    pub on: u8,
}

/// Tells "not sent" from "sent as nothing".
fn given<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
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
    /// null ends it; without it (an older page) it stays what it was
    #[serde(default, deserialize_with = "given")]
    pub repeat: Option<Option<Repeat>>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    /// it came by itself, as the next of a series
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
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
    NewGroup {
        group: String,
        name: String,
        #[serde(default)]
        emoji: String,
        currency: String,
        me: String,
        members: Vec<NewMember>,
    },
    PutGroup {
        group: String,
        name: String,
        #[serde(default)]
        emoji: String,
        currency: String,
        #[serde(default)]
        usual: Option<BTreeMap<String, f64>>,
    },
    PutMember {
        group: String,
        member: String,
        name: String,
    },
    DelMember {
        group: String,
        member: String,
    },
    /// this key is that person
    Sit {
        group: String,
        member: String,
    },
    PutEntry {
        group: String,
        entry: Box<Draft>,
    },
    DelEntry {
        group: String,
        entry: String,
    },
    /// the old link stops working
    NewLink {
        group: String,
    },
    Leave {
        group: String,
    },
    /// don't read the Tricount this group came from any more
    StopTricount {
        group: String,
    },
    MyName {
        name: String,
    },
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewMember {
    pub id: String,
    pub name: String,
}

/// Why something wasn't done, in words for the person who asked.
#[derive(Debug, PartialEq)]
pub struct Refused(pub String);

pub type Done<T> = std::result::Result<T, Refused>;

pub fn no<T>(why: &str) -> Done<T> {
    Err(Refused(why.into()))
}

impl From<rusqlite::Error> for Refused {
    fn from(e: rusqlite::Error) -> Self {
        eprintln!("[store] {e}");
        Refused("The server couldn't save this".into())
    }
}
