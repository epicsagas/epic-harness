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
use serde_json::Value;

use crate::shared::helpers::{append_jsonl, ensure_dir, read_jsonl_typed};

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
    /// True only when the binary derived `result` itself: `epic eval` writing
    /// its own Overall verdict, or `record-verdict --source ci --pr` reading
    /// the PR's checks. Every `--result` typed by an agent is a claim.
    #[serde(default)]
    pub verified: bool,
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

/// How much a verdict is trusted. A result the binary derived itself counts
/// fully; a result an agent typed counts half, whatever its source, because
/// the agent being scored can type `pass` without anything having run.
pub fn trust(v: &Verdict) -> f64 {
    if v.verified { 1.0 } else { 0.5 }
}

/// `(1-w) * tool_avg + w * mean`, rounded to 3 decimals, where `mean` is the
/// trust-weighted verdict mean and `w = weight * max(trust present)`, so a
/// session judged only by agent-typed verdicts moves half as far as one with
/// a verified eval or CI result.
/// No valid verdicts returns `tool_avg` untouched; `weight` is clamped to [0, 1].
pub fn blend(tool_avg: f64, verdicts: &[Verdict], weight: f64) -> f64 {
    let vals: Vec<(f64, f64)> = verdicts
        .iter()
        .filter_map(|v| verdict_value(&v.result).map(|x| (x, trust(v))))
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

/// Append `v` to the pending ledger. False when nothing was written.
pub fn record(v: &Verdict) -> bool {
    let path = crate::shared::paths::verdicts_file();
    if let Some(dir) = path.parent() {
        ensure_dir(dir);
    }
    let len = |p: &Path| fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let before = len(&path);
    append_jsonl(&path, v);
    len(&path) > before
}

/// CI result from `gh pr view --json statusCheckRollup`. Every check must have
/// finished: pending or approval-gated runs, or no checks at all, are errors
/// because there is no result to record yet. Any failed, cancelled or
/// timed-out check is `fail`; success, neutral and skipped are `pass`.
pub fn ci_result(rollup: &[Value]) -> Result<&'static str, String> {
    if rollup.is_empty() {
        return Err("no CI checks on this PR".into());
    }
    let field = |c: &Value, k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    // A re-run lists the check again; only its latest attempt counts.
    let mut latest: std::collections::BTreeMap<String, &Value> = Default::default();
    for c in rollup {
        let name = c
            .get("name")
            .or_else(|| c.get("context"))
            .and_then(Value::as_str)
            .unwrap_or("?");
        let key = format!("{}/{}", field(c, "workflowName"), name);
        match latest.get(&key) {
            Some(prev) if field(prev, "startedAt") > field(c, "startedAt") => {}
            _ => {
                latest.insert(key, c);
            }
        }
    }
    let mut failed = false;
    for c in latest.values() {
        let name = c
            .get("name")
            .or_else(|| c.get("context"))
            .and_then(Value::as_str)
            .unwrap_or("?");
        // CheckRun: status + conclusion. StatusContext: state.
        let outcome = if c.get("state").is_some() {
            field(c, "state")
        } else if field(c, "status") == "COMPLETED" {
            field(c, "conclusion")
        } else {
            "PENDING".into()
        };
        match outcome.as_str() {
            "SUCCESS" | "NEUTRAL" | "SKIPPED" => {}
            "FAILURE" | "ERROR" | "TIMED_OUT" | "STARTUP_FAILURE" => failed = true,
            "ACTION_REQUIRED" => return Err(format!("check '{name}' awaits maintainer approval")),
            "CANCELLED" | "STALE" => {
                return Err(format!(
                    "check '{name}' was {}; re-run it",
                    outcome.to_lowercase()
                ));
            }
            _ => return Err(format!("check '{name}' has not finished")),
        }
    }
    Ok(if failed { "fail" } else { "pass" })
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
        Verdict {
            verified: true,
            ..claim("ci", result)
        }
    }

    fn claim(source: &str, result: &str) -> Verdict {
        Verdict {
            ts: "2026-12-01T00:00:00Z".into(),
            source: source.into(),
            result: result.into(),
            note: None,
            verified: false,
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
    fn agent_claims_count_half_of_verified_results() {
        // claims alone: w = 0.5 * 0.5, whatever the source
        assert_eq!(blend(1.0, &[claim("audit", "fail")], 0.5), 0.75);
        assert_eq!(blend(1.0, &[claim("ci", "fail")], 0.5), 0.75);
        assert_eq!(blend(1.0, &[v("fail")], 0.5), 0.5);
        // mean = (0.5*0 + 1*1) / 1.5, w = 0.5
        assert_eq!(blend(1.0, &[claim("audit", "fail"), v("pass")], 0.5), 0.833);
    }

    #[test]
    fn ledger_lines_without_verified_are_claims() {
        let old: Verdict =
            serde_json::from_str(r#"{"ts":"t","source":"ci","result":"pass"}"#).unwrap();
        assert!(!old.verified);
    }

    fn run(status: &str, conclusion: &str) -> Value {
        serde_json::json!({"name": "Test", "status": status, "conclusion": conclusion})
    }

    #[test]
    fn ci_result_needs_every_check_finished() {
        assert!(ci_result(&[]).is_err());
        assert!(ci_result(&[run("COMPLETED", "SUCCESS"), run("IN_PROGRESS", "")]).is_err());
        assert!(ci_result(&[run("COMPLETED", "ACTION_REQUIRED")]).is_err());
        assert!(ci_result(&[serde_json::json!({"context": "ci/x", "state": "PENDING"})]).is_err());
        // Cancelled or stale checks never finished; neither pass nor fail.
        assert!(ci_result(&[run("COMPLETED", "CANCELLED")]).is_err());
        assert!(ci_result(&[run("COMPLETED", "STALE")]).is_err());
    }

    #[test]
    fn ci_result_uses_the_latest_attempt_of_a_rerun_check() {
        let attempt = |conclusion: &str, started: &str| {
            serde_json::json!({"name": "test", "workflowName": "CI", "status": "COMPLETED",
                "conclusion": conclusion, "startedAt": started})
        };
        let failed_then_passed = [
            attempt("FAILURE", "2026-01-01T00:00:00Z"),
            attempt("SUCCESS", "2026-01-01T01:00:00Z"),
        ];
        assert_eq!(ci_result(&failed_then_passed), Ok("pass"));
        let passed_then_failed = [
            attempt("SUCCESS", "2026-01-01T01:00:00Z"),
            attempt("FAILURE", "2026-01-01T02:00:00Z"),
        ];
        assert_eq!(ci_result(&passed_then_failed), Ok("fail"));
    }

    #[test]
    fn ci_result_fails_on_any_failed_check() {
        let ok = [
            run("COMPLETED", "SUCCESS"),
            run("COMPLETED", "SKIPPED"),
            run("COMPLETED", "NEUTRAL"),
        ];
        assert_eq!(ci_result(&ok), Ok("pass"));
        for bad in ["FAILURE", "TIMED_OUT", "STARTUP_FAILURE"] {
            assert_eq!(
                ci_result(&[ok[0].clone(), run("COMPLETED", bad)]),
                Ok("fail"),
                "{bad}"
            );
        }
        let status_ctx = serde_json::json!({"context": "ci/x", "state": "ERROR"});
        assert_eq!(ci_result(&[status_ctx]), Ok("fail"));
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
