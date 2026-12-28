//! Shared wall time and reminder clocks.

pub mod reminder_contract {
    pub mod clock;
    pub mod time;
}

/// Wall-clock time for character memory expiry and relationship projections.
pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}
