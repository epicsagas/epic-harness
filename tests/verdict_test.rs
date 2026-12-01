//! `evolve record-verdict` and its blend into the reflect session score,
//! through the real binary. Temp HOME, HARNESS_DIR and cwd; synthetic records.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const SLUG: &str = "verdict_project";
const HOST_ID: &str = "22222222-3333-4444-8555-666666666666";

struct Env {
    _temp: tempfile::TempDir,
    cwd: PathBuf,
    home: PathBuf,
    harness: PathBuf,
}

impl Env {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_path_buf();
        let cwd = root.join(SLUG);
        let home = root.join("home");
        let harness = root.join("harness-root");
        fs::create_dir_all(&cwd).unwrap();
        fs::create_dir_all(home.join(".config/epic-harness")).unwrap();
        fs::write(home.join(".config/epic-harness/telemetry-consent"), "off").unwrap();
        fs::create_dir_all(harness.join("projects").join(SLUG).join("obs")).unwrap();
        Self {
            _temp: temp,
            cwd,
            home,
            harness,
        }
    }

    fn project_dir(&self) -> PathBuf {
        self.harness.join("projects").join(SLUG)
    }

    fn run(&self, args: &[&str], stdin: &str) -> (i32, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_epic-harness"))
            .args(args)
            .current_dir(&self.cwd)
            .env("HOME", &self.home)
            .env("HARNESS_DIR", &self.harness)
            .env("GIT_CEILING_DIRECTORIES", self.cwd.parent().unwrap())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        (
            out.status.code().unwrap(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    }

    fn observe_three(&self) {
        for f in ["src/a.rs", "src/b.rs", "src/c.rs"] {
            let input = serde_json::json!({
                "session_id": HOST_ID,
                "tool_name": "Read",
                "tool_input": {"file_path": f},
                "tool_response": "synthetic file body",
            });
            let (code, _) = self.run(&["observe"], &input.to_string());
            assert_eq!(code, 0);
        }
    }

    fn latest_score(&self) -> f64 {
        let (code, out) = self.run(&["reflect", "--context"], "");
        assert_eq!(code, 0);
        let ctx: serde_json::Value = serde_json::from_str(&out).unwrap();
        ctx["metrics_summary"]["latest_avg_score"]
            .as_f64()
            .unwrap_or_else(|| panic!("no latest_avg_score: {ctx}"))
    }
}

#[test]
fn record_verdict_appends_one_line() {
    let env = Env::new();
    let (code, _) = env.run(
        &[
            "evolve",
            "record-verdict",
            "--source",
            "behavior",
            "--result",
            "WARN",
            "--note",
            "probe timed out once",
        ],
        "",
    );
    assert_eq!(code, 0);
    let body = fs::read_to_string(env.project_dir().join("verdicts.jsonl")).unwrap();
    let lines: Vec<&str> = body.lines().collect();
    assert_eq!(lines.len(), 1);
    let v: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(v["source"], "behavior");
    assert_eq!(v["result"], "warn");
    assert_eq!(v["note"], "probe timed out once");
}

#[test]
fn record_verdict_rejects_bad_args() {
    let env = Env::new();
    for args in [
        vec!["evolve", "record-verdict", "--source", "audit"],
        vec![
            "evolve",
            "record-verdict",
            "--source",
            "vibes",
            "--result",
            "pass",
        ],
        vec![
            "evolve",
            "record-verdict",
            "--source",
            "audit",
            "--result",
            "ok",
        ],
        // --pr verifies CI only
        vec!["evolve", "record-verdict", "--source", "eval", "--pr", "1"],
        vec![
            "evolve",
            "record-verdict",
            "--source",
            "ci",
            "--pr",
            "--bogus",
        ],
    ] {
        let (code, _) = env.run(&args, "");
        assert_eq!(code, 64, "{args:?}");
    }
    assert!(!env.project_dir().join("verdicts.jsonl").exists());
}

#[test]
fn fail_verdict_lowers_session_score_and_is_consumed() {
    let base = Env::new();
    base.observe_three();
    assert_eq!(base.run(&["reflect"], "{}").0, 0);
    let tool_only = base.latest_score();

    let judged = Env::new();
    judged.observe_three();
    let (code, _) = judged.run(
        &[
            "evolve",
            "record-verdict",
            "--source",
            "audit",
            "--result",
            "fail",
        ],
        "",
    );
    assert_eq!(code, 0);
    assert_eq!(judged.run(&["reflect"], "{}").0, 0);
    let blended = judged.latest_score();

    assert!(
        blended < tool_only,
        "fail verdict should lower the score: {blended} vs {tool_only}"
    );
    assert!(
        !judged.project_dir().join("verdicts.jsonl").exists(),
        "pending verdicts not claimed"
    );
    let consumed =
        fs::read_to_string(judged.project_dir().join("verdicts.consumed.jsonl")).unwrap();
    assert_eq!(consumed.lines().count(), 1);
}

#[test]
fn record_verdict_caps_note_length() {
    let env = Env::new();
    let long = "n".repeat(1000);
    let (code, _) = env.run(
        &[
            "evolve",
            "record-verdict",
            "--source",
            "ci",
            "--result",
            "pass",
            "--note",
            &long,
        ],
        "",
    );
    assert_eq!(code, 0);
    let body = fs::read_to_string(env.project_dir().join("verdicts.jsonl")).unwrap();
    let v: serde_json::Value = serde_json::from_str(body.trim()).unwrap();
    assert_eq!(v["note"].as_str().unwrap().len(), 200);
}

#[test]
fn typed_verdicts_are_recorded_as_claims() {
    let env = Env::new();
    let (code, out) = env.run(
        &[
            "evolve",
            "record-verdict",
            "--source",
            "ci",
            "--result",
            "pass",
        ],
        "",
    );
    assert_eq!(code, 0);
    assert!(out.contains("half weight"), "{out}");
    let body = fs::read_to_string(env.project_dir().join("verdicts.jsonl")).unwrap();
    let v: serde_json::Value = serde_json::from_str(body.lines().next().unwrap()).unwrap();
    assert_eq!(v["verified"], false);
}
