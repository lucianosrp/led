//! What led's terminal tool (`cli/`) and its server (`server/`) both need, once.

pub mod day;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
pub mod money;
pub mod random;
pub mod rates;
pub mod tricount;

/// Three capital letters, like HKD.
pub fn is_ccy(s: &str) -> bool {
    s.len() == 3 && s.bytes().all(|b| b.is_ascii_uppercase())
}
