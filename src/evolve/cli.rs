//! evolve CLI — host-agent skill synthesis handshake.
//!
//! `epic-harness evolve accept-synth` is the consume side of the
//! pending-synthesis manifest protocol (`src/evolve/synthesis.rs`). A host
//! agent (claude/codex/agy, using its own subagent mechanism with no model
//! specified) reads a pending manifest, synthesizes a better skill body from
//! the evidence, and pipes the body here. We validate it, re-run the Critic
//! falsifiability gate, overwrite the template skill, and mark the manifest
//! consumed. Host-agnostic: this code never names a CLI or model.

use std::fs;
use std::io::IsTerminal;

use crate::evolve::critic::{Critic, CriticVerdict};
use crate::evolve::edits::EditManifest;
use crate::evolve::skills::{gate_skills, write_skill_with_meta};
use crate::evolve::synthesis::{assemble_skill, find_pending, mark_consumed, validate_body};
use crate::shared::evolution::{EditType, Metrics};
use crate::shared::helpers::{append_jsonl, hint, parse_persisted_json, read_stdin_bounded};
use crate::shared::paths::{evolved_dir, manifests_file, metrics_file, project_slug};

const EXIT_OK: i32 = 0;
const EXIT_NO_MANIFEST: i32 = 2;
const EXIT_VALIDATE: i32 = 3;
const EXIT_DOWNGRADE: i32 = 4;
const EXIT_CRITIC: i32 = 5;
const EXIT_IO: i32 = 6;
const EXIT_USAGE: i32 = 64;

/// Entry point. `args[0]` is `"evolve"`.
pub fn run(args: &[String]) -> i32 {
    let sub = args.get(1).map(|s| s.as_str()).unwrap_or("");
    match sub {
        "accept-synth" => run_accept_synth(&args[2..]),
        "reconcile" => super::outcomes::run_reconcile(&args[2..]),
        "record-pr" => super::outcomes::run_record_pr(&args[2..]),
        "status" => super::outcomes::run_status(),
        "record-verdict" => run_record_verdict(&args[2..]),
        "" => {
            eprintln!(
                "usage: epic-harness evolve <accept-synth | reconcile | record-pr | record-verdict | status>"
            );
            EXIT_USAGE
        }
        other => {
            eprintln!("unknown evolve subcommand: '{other}'");
            eprintln!("available: accept-synth, reconcile, record-pr, record-verdict, status");
            EXIT_USAGE
        }
    }
}

/// `record-verdict --source <audit|behavior|eval|ci> --result <pass|warn|fail> [--note TEXT]`
/// or `record-verdict --source ci --pr <url|number>`, which reads the result
/// from the PR's checks instead of trusting a typed one.
fn run_record_verdict(args: &[String]) -> i32 {
    use crate::evolve::verdicts::{
        NOTE_MAX_CHARS, SOURCES, Verdict, ci_result, record, verdict_value,
    };
    const USAGE: &str = "usage: epic-harness evolve record-verdict --source <audit|behavior|eval|ci> --result <pass|warn|fail> [--note TEXT]\n       epic-harness evolve record-verdict --source ci --pr <url|number> [--note TEXT]";
    // Reports print PASS/WARN/FAIL; accept any case rather than drop the verdict.
    let source = flag(args, "--source")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut result = flag(args, "--result")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let pr = flag(args, "--pr").filter(|p| !p.is_empty());
    let mut verified = false;
    if let Some(pr) = &pr {
        if source != "ci" || pr.starts_with('-') {
            eprintln!("{USAGE}");
            return EXIT_USAGE;
        }
        let checked = match gh_check_rollup(pr).and_then(|r| ci_result(&r)) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("no CI verdict recorded: {e}");
                return EXIT_IO;
            }
        };
        if !result.is_empty() && result != checked {
            eprintln!("--result {result} ignored: the PR's checks say {checked}");
        }
        result = checked.to_string();
        verified = true;
    }
    if !SOURCES.contains(&source.as_str()) || verdict_value(&result).is_none() {
        eprintln!("{USAGE}");
        return EXIT_USAGE;
    }
    let v = Verdict {
        ts: crate::shared::helpers::now_iso(),
        source,
        result,
        note: flag(args, "--note")
            .filter(|n| !n.is_empty())
            .map(|n| n.chars().take(NOTE_MAX_CHARS).collect()),
        verified,
    };
    if !record(&v) {
        eprintln!(
            "could not write {}",
            crate::shared::paths::verdicts_file().display()
        );
        return EXIT_IO;
    }
    let how = if v.verified {
        "verified"
    } else {
        "claimed, half weight"
    };
    println!("recorded {} verdict: {} ({how})", v.source, v.result);
    EXIT_OK
}

/// `statusCheckRollup` of a PR (checks on its head commit).
fn gh_check_rollup(pr: &str) -> Result<Vec<serde_json::Value>, String> {
    let out = std::process::Command::new("gh")
        .args(["pr", "view", pr, "--json", "statusCheckRollup,headRefOid"])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("gh not runnable: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(err
            .lines()
            .next()
            .unwrap_or("gh pr view failed")
            .to_string());
    }
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("gh output not JSON: {e}"))?;
    // Only the checks on this checkout's commit say anything about this work.
    let head = crate::test_guard::git(&["rev-parse", "HEAD"])?;
    let pr_head = v.get("headRefOid").and_then(|h| h.as_str()).unwrap_or("");
    if pr_head != head.trim() {
        return Err(format!(
            "the PR's head ({}) is not this checkout's HEAD ({}); push first or run from the PR's branch",
            pr_head.get(..8).unwrap_or(pr_head),
            head.trim().get(..8).unwrap_or(head.trim())
        ));
    }
    Ok(v.get("statusCheckRollup")
        .and_then(|c| c.as_array())
        .cloned()
        .unwrap_or_default())
}

fn run_accept_synth(args: &[String]) -> i32 {
    let skill = match flag(args, "--skill") {
        Some(s) if !s.is_empty() => s,
        _ => {
            eprintln!("missing required --skill <name>");
            return EXIT_USAGE;
        }
    };
    let file = flag(args, "--file");
    let stdin_flag = args.iter().any(|a| a == "--stdin");

    if file.is_some() && stdin_flag {
        eprintln!("pass either --file or --stdin, not both");
        return EXIT_USAGE;
    }

    // 1. Read the synthesized body.
    let raw = if let Some(path) = file {
        match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("cannot read '{path}': {e}");
                return EXIT_IO;
            }
        }
    } else if stdin_flag || !std::io::stdin().is_terminal() {
        // Bounded read: headless callers hold stdin open with no EOF, and a
        // bare read_to_string hung here forever (same class as the hook
        // stdin hang fixed in main.rs).
        match read_stdin_bounded() {
            Some(s) => s,
            None if stdin_flag => {
                eprintln!("cannot read body from stdin (timed out waiting for input)");
                return EXIT_IO;
            }
            None => {
                // No explicit --stdin and no payload arrived — the caller
                // almost certainly forgot --file/--stdin, not hung stdin.
                eprintln!("provide the synthesized body via --file <path> or --stdin");
                return EXIT_USAGE;
            }
        }
    } else {
        eprintln!("provide the synthesized body via --file <path> or --stdin");
        return EXIT_USAGE;
    };

    // 2. Resolve the pending manifest (join key = skill name).
    let pending = match find_pending(&skill) {
        Some(p) => p,
        None => {
            eprintln!("no pending-synthesis manifest for skill '{skill}'");
            return EXIT_NO_MANIFEST;
        }
    };

    // 3. Validate the body.
    let body = match validate_body(&raw) {
        Some(b) => b,
        None => {
            eprintln!(
                "body rejected: must be 80-6000 chars, no smuggled frontmatter, and contain '## Process' and '## Red Flags'"
            );
            return EXIT_VALIDATE;
        }
    };

    // 4. Reassemble canonical frontmatter.
    let assembled = assemble_skill(&skill, &pending.origin, &body);

    // 5. Higher-confidence guard: refuse to downgrade a skill that a later
    //    reflect re-seeded at higher confidence.
    let existing_conf = fs::read_to_string(evolved_dir().join(&skill).join("meta.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("confidence").and_then(|c| c.as_f64()));
    if let Some(c) = existing_conf
        && c > pending.confidence + 1e-9
    {
        eprintln!(
            "existing skill '{skill}' has higher confidence ({c:.2} > {:.2}); refusing to downgrade",
            pending.confidence
        );
        return EXIT_DOWNGRADE;
    }

    // 6. Critic falsifiability gate — same gate as seed time. reward hacking
    //    suppresses a claimed score lift.
    let manifest = EditManifest {
        edit_type: EditType::AddSkill,
        target: skill.clone(),
        intended_effect: format!(
            "Upgrade evolved skill {skill} with a synthesized body ({})",
            pending.origin
        ),
        predicted_impact: format!(
            "Lift avg_score_with by reducing {} failures (confidence {:.2})",
            pending.origin, pending.confidence
        ),
    };
    let loaded = crate::store::runtime::block_on(async {
        let pool = crate::store::pool::harness_pool().await?;
        let slug = project_slug();
        let m = crate::store::metrics::load_metrics_scoped_pool(&pool, Some(&slug))
            .await
            .map_err(std::io::Error::other)?;
        // The shared loader treats a failed flag read as false; the gate must not.
        let flag = sqlx::query_scalar::<_, String>(
            "SELECT value FROM metrics_state WHERE key = 'reward_hacking_suspected' \
             AND project = ? LIMIT 1",
        )
        .bind(&slug)
        .fetch_optional(&pool)
        .await
        .map(|v| v.is_some_and(|v| v == "true" || v == "1"))
        .map_err(std::io::Error::other);
        Ok::<_, std::io::Error>((m, flag))
    });
    let metrics: Metrics = match loaded {
        Ok((mut m, flag)) => match flag {
            Ok(f) => {
                m.reward_hacking_suspected = f;
                m
            }
            Err(e) => {
                eprintln!("cannot read the reward-hacking flag for the gate: {e}");
                return EXIT_IO;
            }
        },
        Err(e) => match fs::read_to_string(metrics_file())
            .ok()
            .and_then(|s| parse_persisted_json::<Metrics>(&s).ok())
        {
            Some(m) => {
                eprintln!("warning: SQLite metrics unavailable ({e}); using metrics.json");
                m
            }
            None => {
                eprintln!("cannot load metrics for the reward-hacking gate: {e}");
                return EXIT_IO;
            }
        },
    };
    if let CriticVerdict::Reject(reason) = Critic::verify_against_evidence(&manifest, &[], &metrics)
    {
        eprintln!("critic rejected: {reason}");
        return EXIT_CRITIC;
    }

    // 7. Apply, gate, mark consumed, ledger. A failed install or mark leaves the
    //    manifest pending and writes no ledger entry.
    if let Err(e) = write_skill_with_meta(
        &skill,
        &assembled,
        &pending.origin,
        pending.confidence,
        true,
    ) {
        eprintln!("failed to install skill '{skill}': {e}");
        return EXIT_IO;
    }
    gate_skills();
    if let Err(e) = mark_consumed(&skill) {
        eprintln!("skill '{skill}' installed but its manifest could not be marked consumed: {e}");
        return EXIT_IO;
    }
    append_jsonl(&manifests_file(), &manifest);
    hint(
        "evolve",
        &format!("synthesized body accepted for skill '{skill}'"),
    );
    EXIT_OK
}

/// Minimal `--flag value` / `--flag=value` parser (mirrors main.rs).
fn flag(args: &[String], name: &str) -> Option<String> {
    let eq = format!("{name}=");
    args.iter()
        .find(|a| a.starts_with(&eq))
        .map(|a| a[eq.len()..].to_string())
        .or_else(|| {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // ── flag() parser ──────────────────────────────────────

    #[test]
    fn flag_reads_space_separated_value() {
        let a = args(&["--skill", "evo-fix-test-fail"]);
        assert_eq!(flag(&a, "--skill").as_deref(), Some("evo-fix-test-fail"));
    }

    #[test]
    fn flag_reads_equals_separated_value() {
        let a = args(&["--skill=evo-fix-test-fail"]);
        assert_eq!(flag(&a, "--skill").as_deref(), Some("evo-fix-test-fail"));
    }

    #[test]
    fn flag_missing_returns_none() {
        let a = args(&["--file", "body.md"]);
        assert_eq!(flag(&a, "--skill"), None);
    }

    #[test]
    fn flag_at_end_with_no_value_returns_none() {
        let a = args(&["--skill"]);
        assert_eq!(flag(&a, "--skill"), None);
    }

    // ── run() dispatch ─────────────────────────────────────

    #[test]
    fn run_with_no_subcommand_is_usage_error() {
        assert_eq!(run(&args(&["evolve"])), EXIT_USAGE);
    }

    #[test]
    fn run_with_unknown_subcommand_is_usage_error() {
        assert_eq!(run(&args(&["evolve", "bogus"])), EXIT_USAGE);
    }

    // ── run_accept_synth: validation branches that never touch
    //    harness_dir() (a process-global LazyLock, so filesystem-backed
    //    end-to-end coverage belongs in an integration test, not here) ──

    #[test]
    fn accept_synth_missing_skill_is_usage_error() {
        let a = args(&["evolve", "accept-synth", "--file", "body.md"]);
        assert_eq!(run(&a), EXIT_USAGE);
    }

    #[test]
    fn accept_synth_empty_skill_is_usage_error() {
        let a = args(&["evolve", "accept-synth", "--skill", "", "--stdin"]);
        assert_eq!(run(&a), EXIT_USAGE);
    }

    #[test]
    fn accept_synth_file_and_stdin_together_is_usage_error() {
        let a = args(&[
            "evolve",
            "accept-synth",
            "--skill",
            "evo-fix-test-fail",
            "--file",
            "body.md",
            "--stdin",
        ]);
        assert_eq!(run(&a), EXIT_USAGE);
    }

    #[test]
    fn accept_synth_unreadable_file_is_io_error() {
        let a = args(&[
            "evolve",
            "accept-synth",
            "--skill",
            "evo-fix-test-fail",
            "--file",
            "/nonexistent/path/does-not-exist-8f3a.md",
        ]);
        assert_eq!(run(&a), EXIT_IO);
    }

    #[test]
    fn accept_synth_no_source_is_usage_error() {
        // Neither --file nor --stdin, and stdin is not piped in a `cargo test`
        // process — falls through to the "provide a source" branch.
        let a = args(&["evolve", "accept-synth", "--skill", "evo-fix-test-fail"]);
        // Only assert this when stdin is actually a terminal (interactive);
        // under a CI runner with redirected stdin this could read from stdin
        // instead, so skip rather than flake.
        if std::io::stdin().is_terminal() {
            assert_eq!(run(&a), EXIT_USAGE);
        }
    }
}
