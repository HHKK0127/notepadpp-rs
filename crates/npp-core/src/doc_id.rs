//! Short unique identifiers for tabs/documents.
//!
//! Every open tab gets an opaque session-id-style identifier (`doc-<time>-<rand>`)
//! that is preserved across save/rename and persisted in `session.json` and
//! `.npp-work` workspace files.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Generate a new unique document id, e.g. `doc-19b3a5f0c2d-a1b2c3`.
///
/// Combines the wall clock (milliseconds and nanoseconds), the process id and
/// a per-process counter into 24 pseudo-random bits. No external crate needed.
pub fn new_doc_id() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let millis = now.as_millis() as u64;
    let nanos = u64::from(now.subsec_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = u64::from(std::process::id());

    // SplitMix64-style mixing so consecutive calls in the same millisecond
    // differ in the low 24 bits as well.
    let mut mixed = millis ^ (nanos << 32) ^ pid.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    mixed ^= count.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^= mixed >> 31;

    format!("doc-{millis:x}-{:06x}", mixed & 0xFF_FFFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn generated_ids_are_unique_and_well_formed() {
        let ids: HashSet<String> = (0..1000).map(|_| new_doc_id()).collect();
        assert_eq!(ids.len(), 1000);
        for id in &ids {
            assert!(id.starts_with("doc-"), "unexpected prefix: {id}");
            assert!(id.len() <= 32, "id too long: {id}");
        }
    }
}
