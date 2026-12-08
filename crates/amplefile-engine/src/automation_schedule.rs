//! Scheduled slots and the release's deterministic catch-up delay.
use super::millis;
use serde_json::Value;

pub(super) struct DueSlot {
    pub at: u64,
    pub ready_at: u64,
    pub resume: bool,
    pub skip: bool,
}

pub(super) fn catch_up_delay(id: &str) -> u64 {
    // Declaration IDs are ASCII. The release hashes the owner and job key
    // together with 32-bit wrapping arithmetic.
    let value = b"amplefile.automation\0"
        .iter()
        .copied()
        .chain(id.bytes())
        .fold(0u32, |value, byte| {
            value.wrapping_mul(31).wrapping_add(u32::from(byte))
        });
    1_000 + u64::from(value % 30_000)
}

pub(super) fn due_slot(row: &Value, now: u64, missed_through: u64) -> Option<DueSlot> {
    let declaration = &row["declaration"];
    let trigger = &declaration["trigger"];
    let at = match trigger["kind"].as_str()? {
        "interval" => {
            let last = millis(&row["lastScheduledAt"])?;
            let interval = trigger["intervalMinutes"].as_u64()?.checked_mul(60_000)?;
            let first = last.checked_add(interval)?;
            if interval == 0 || first > now {
                return None;
            }
            let until = if first <= missed_through {
                now.min(missed_through)
            } else {
                now
            };
            last + (until - last) / interval * interval
        }
        "at" if row.get("atOccurrence").is_none() => millis(&trigger["at"])?,
        _ => return None,
    };
    if at > now {
        return None;
    }
    let resume = at <= missed_through;
    let skip = resume && trigger["kind"] == "at" && trigger["ifMissed"] == "skip";
    let ready_at = if resume && !skip {
        missed_through.saturating_add(catch_up_delay(declaration["id"].as_str()?))
    } else {
        at
    };
    Some(DueSlot {
        at,
        ready_at,
        resume,
        skip,
    })
}
