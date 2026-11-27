//! Local time labels for the programme guide. The guide itself is in `openiptv-core`.

use chrono::{DateTime, Local};

pub use openiptv_core::guide::*;

fn local(timestamp: i64) -> Option<DateTime<Local>> {
    DateTime::from_timestamp(timestamp, 0).map(|time| time.with_timezone(&Local))
}

pub fn time_label(timestamp: i64, twenty_four: bool) -> String {
    let pattern = if twenty_four { "%H:%M" } else { "%-I:%M %p" };
    local(timestamp).map(|time| time.format(pattern).to_string()).unwrap_or_default()
}

pub fn day_label(timestamp: i64) -> String {
    local(timestamp).map(|time| time.format("%a %-d %b").to_string()).unwrap_or_default()
}
