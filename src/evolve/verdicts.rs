//! Independent verdict ledger.
//!
//! The per-tool-call composite score measures whether the agent's tools
//! succeeded, which the agent itself drives. Verdicts come from evaluators
//! the generating agent does not control: audit modes run by read-only
//! reviewer agents, the runtime `audit:behavior` probe, `epic eval`, and CI.
//! `epic-harness evolve record-verdict` appends them to
//! `$HARNESS_DIR/projects/{slug}/verdicts.jsonl`; the next reflect round that
//! analyzes observations consumes them exactly once (moving them to
//! `verdicts.consumed.jsonl`) and blends their mean into the session
//! `avg_score` before stagnation and attribution read it.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::shared::helpers::{append_jsonl, read_jsonl_typed};

pub const SOURCES: [&str; 4] = ["audit", "behavior", "eval", "ci"];

/// `--note` is free text kept in the harness dir; cap it so a pasted log
/// cannot bloat the ledger.
pub const NOTE_MAX_CHARS: usize = 200;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Verdict {
    pub ts: String,
    /// audit | behavior | eval | ci
    pub source: String,
    /// pass | warn | fail
    pub result: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// pass = 1.0, warn = 0.5, fail = 0.0; anything else is not a verdict.
pub fn verdict_value(result: &str) -> Option<f64> {
    match result {
        "pass" => Some(1.0),
        "warn" => Some(0.5),
        "fail" => Some(0.0),
        _ => None,
    }
}

/// How much a source is trusted. ci, eval and behavior come from running
/// code; audit is an LLM reviewer whose accuracy has not been measured.
pub fn source_weight(source: &str) -> f64 {
    if source == "audit" { 0.5 } else { 1.0 }
}

/// `(1-w) * tool_avg + w * mean`, rounded to 3 decimals, where `mean` is the
/// source-weighted verdict mean and `w = weight * max(source weight present)`,
/// so a session judged only by audit moves half as far as one judged by CI.
/// No valid verdicts returns `tool_avg` untouched; `weight` is clamped to [0, 1].
pub fn blend(tool_avg: f64, verdicts: &[Verdict], weight: f64) -> f64 {
    let vals: Vec<(f64, f64)> = verdicts
        .iter()
        .filter_map(|v| verdict_value(&v.result).map(|x| (x, source_weight(&v.source))))
        .collect();
    if vals.is_empty() {
        return tool_avg;
    }
    let weight = if weight.is_finite() {
        weight.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let total: f64 = vals.iter().map(|(_, sw)| sw).sum();
    let mean = vals.iter().map(|(x, sw)| x * sw).sum::<f64>() / total;
    let w = weight * vals.iter().map(|(_, sw)| *sw).fold(0.0, f64::max);
    (((1.0 - w) * tool_avg + w * mean) * 1000.0).round() / 1000.0
}

/// Claim every pending verdict and log it to `consumed`. Returns the records
/// (malformed lines are skipped).
///
/// The file is renamed before it is read, so a verdict recorded while this
/// runs lands in a fresh pending file for the next round instead of being
/// truncated away, and a crash after the claim can never blend the same
/// verdicts twice (at-most-once; `consumed` is an audit log only).
pub fn take_pending(pending: &Path, consumed: &Path) -> Vec<Verdict> {
    let claimed = pending.with_extension("jsonl.claimed");
    if fs::rename(pending, &claimed).is_err() {
        return Vec::new();
    }
    let records: Vec<Verdict> = read_jsonl_typed(&claimed);
    let _ = fs::remove_file(&claimed);
    for r in &records {
        append_jsonl(consumed, r);
    }
    records
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(result: &str) -> Verdict {
        src("ci", result)
    }

    fn src(source: &str, result: &str) -> Verdict {
        Verdict {
            ts: "2026-12-01T00:00:00Z".into(),
            source: source.into(),
            result: result.into(),
            note: None,
        }
    }

    #[test]
    fn values_map_pass_warn_fail() {
        assert_eq!(verdict_value("pass"), Some(1.0));
        assert_eq!(verdict_value("warn"), Some(0.5));
        assert_eq!(verdict_value("fail"), Some(0.0));
        assert_eq!(verdict_value("PASS"), None);
    }

    #[test]
    fn no_verdicts_keeps_tool_score() {
        assert_eq!(blend(0.93, &[], 0.3), 0.93);
        assert_eq!(blend(0.93, &[v("bogus")], 0.3), 0.93);
    }

    #[test]
    fn fail_pulls_score_down_by_weight() {
        // 0.7 * 1.0 + 0.3 * 0.0
        assert_eq!(blend(1.0, &[v("fail")], 0.3), 0.7);
        // mean(pass, warn) = 0.75 → 0.7 * 0.5 + 0.3 * 0.75
        assert_eq!(blend(0.5, &[v("pass"), v("warn")], 0.3), 0.575);
    }

    #[test]
    fn audit_counts_half_of_deterministic_sources() {
        // audit alone: w = 0.5 * 0.5
        assert_eq!(blend(1.0, &[src("audit", "fail")], 0.5), 0.75);
        assert_eq!(blend(1.0, &[src("ci", "fail")], 0.5), 0.5);
        // mean = (0.5*0 + 1*1) / 1.5, w = 0.5
        assert_eq!(
            blend(1.0, &[src("audit", "fail"), src("ci", "pass")], 0.5),
            0.833
        );
    }

    #[test]
    fn weight_is_clamped() {
        assert_eq!(blend(1.0, &[v("fail")], 2.0), 0.0);
        assert_eq!(blend(1.0, &[v("fail")], -1.0), 1.0);
        assert_eq!(blend(1.0, &[v("fail")], f64::NAN), 1.0);
    }

    #[test]
    fn take_pending_moves_records_once() {
        let dir = tempfile::tempdir().unwrap();
        let pending = dir.path().join("verdicts.jsonl");
        let consumed = dir.path().join("verdicts.consumed.jsonl");
        append_jsonl(&pending, &v("pass"));
        append_jsonl(&pending, &v("fail"));

        let got = take_pending(&pending, &consumed);
        assert_eq!(got.len(), 2);
        assert!(!pending.exists());
        assert_eq!(read_jsonl_typed::<Verdict>(&consumed).len(), 2);
        // A verdict recorded after the claim waits for the next round.
        append_jsonl(&pending, &v("warn"));
        assert_eq!(take_pending(&pending, &consumed).len(), 1);

        // Nothing left after that.
        assert!(take_pending(&pending, &consumed).is_empty());
        assert_eq!(read_jsonl_typed::<Verdict>(&consumed).len(), 3);
    }

    #[test]
    fn take_pending_without_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let got = take_pending(&dir.path().join("none.jsonl"), &dir.path().join("c.jsonl"));
        assert!(got.is_empty());
        assert!(!dir.path().join("c.jsonl").exists());
    }
}
