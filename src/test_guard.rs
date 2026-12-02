//! `epic-harness test-guard` — flag test weakening in a diff.
//!
//! The cheapest way to make a failing suite pass is to delete the test, drop
//! its assertions, or mark it skipped. This diffs the working tree against the
//! merge-base of `--base` and counts those moves with fixed patterns, so the
//! audit gets a deterministic signal instead of trusting a reviewer to notice.
//! A removal in any one file is a finding even when another file gains a
//! test, so a moved test needs the stated reason the audit asks for.

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

const EXIT_FINDINGS: i32 = 1;
const EXIT_GIT: i32 = 2;
const EXIT_USAGE: i32 = 64;

static TEST_DEF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"#\[(?:\w+::)*test\b|#\[rstest\b|\bdef test_|\bfunc [Tt]est[A-Z_]|^\s*x?(?:it|test)(?:\.(?:each\(.*?\)|skip|only|todo))?\s*\(|@Test\b",
    )
    .unwrap()
});
static ASSERTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bassert|(?:^|[^.\w])expect\(|\brequire\.|\bXCTAssert|\.should\b|\bt\.(?:Error|Fatal)f?\(")
        .unwrap()
});
static SKIP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"#\[ignore\b|@pytest\.mark\.(?:skip|xfail)|@unittest\.skip|\b(?:it|test|describe)\.(?:skip|todo)\(|\bx(?:it|describe|test)\(|\bt\.Skip(?:Now|f)?\(|@Disabled\b|@Ignore\b",
    )
    .unwrap()
});
static TEST_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:^|/)(?:tests?|spec|__tests__)/|_test\.[A-Za-z]+$|\.(?:test|spec)\.[A-Za-z]+$|(?:^|/)test_[^/]+\.py$|_spec\.rb$|Tests?\.(?:java|kt|swift|cs)$",
    )
    .unwrap()
});

/// Prose and data files: an "assert" there is not an assertion.
const NON_CODE_EXT: &[&str] = &[
    "md", "markdown", "txt", "rst", "json", "yaml", "yml", "toml", "lock", "csv", "html",
];

fn is_non_code(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, e)| NON_CODE_EXT.contains(&e.to_ascii_lowercase().as_str()))
}

#[derive(Default, Clone, Copy)]
struct Counts {
    tests: i64,
    asserts: i64,
    skips: i64,
}

/// A commented-out test is a removed test, so comment lines count as nothing.
/// `#[` is a Rust attribute, not a comment.
fn is_comment(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("//")
        || t.starts_with("/*")
        || t.starts_with('*')
        || (t.starts_with('#') && !t.starts_with("#["))
}

impl Counts {
    fn add_line(&mut self, line: &str) {
        if is_comment(line) {
            return;
        }
        self.tests += TEST_DEF.find_iter(line).count() as i64;
        self.asserts += ASSERTION.find_iter(line).count() as i64;
        self.skips += SKIP.find_iter(line).count() as i64;
    }
}

#[derive(Serialize, Debug, PartialEq)]
pub struct FileDelta {
    pub file: String,
    pub tests_removed: i64,
    pub assertions_removed: i64,
    pub skips_added: i64,
}

#[derive(Serialize, Debug)]
pub struct Report {
    pub base: String,
    pub merge_base: String,
    pub deleted_test_files: Vec<String>,
    pub tests_removed: i64,
    pub assertions_removed: i64,
    pub skips_added: i64,
    pub files: Vec<FileDelta>,
    pub weakened: bool,
}

/// Net counts per file from a `git diff -U0` body: (added, removed).
fn count_diff(diff: &str) -> BTreeMap<String, (Counts, Counts)> {
    let mut out: BTreeMap<String, (Counts, Counts)> = BTreeMap::new();
    let (mut file, mut old_path, mut in_hunk) = (None::<String>, None::<String>, false);
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            (file, old_path, in_hunk) = (None, None, false);
            continue;
        }
        if !in_hunk {
            if let Some(p) = line.strip_prefix("--- ") {
                old_path = p.strip_prefix("a/").map(str::to_string);
            } else if let Some(p) = line.strip_prefix("+++ ") {
                file = p
                    .strip_prefix("b/")
                    .map(str::to_string)
                    .or(old_path.clone());
            } else if line.starts_with("@@") {
                in_hunk = true;
            }
            continue;
        }
        if line.starts_with("@@") {
            continue;
        }
        let Some(path) = file.as_deref() else {
            continue;
        };
        if is_non_code(path) {
            continue;
        }
        let entry = out.entry(path.to_string()).or_default();
        if let Some(added) = line.strip_prefix('+') {
            entry.0.add_line(added);
        } else if let Some(removed) = line.strip_prefix('-') {
            entry.1.add_line(removed);
        }
    }
    out
}

pub(crate) fn git(args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    if !out.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn resolve_base(explicit: Option<&str>) -> Result<String, String> {
    let candidates: Vec<&str> = match explicit {
        Some(b) => vec![b],
        None => vec!["origin/HEAD", "main", "master"],
    };
    for c in &candidates {
        if git(&[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{c}^{{commit}}"),
        ])
        .is_ok()
        {
            return Ok(c.to_string());
        }
    }
    Err(format!(
        "no base ref found (tried {})",
        candidates.join(", ")
    ))
}

pub fn analyze(base: &str) -> Result<Report, String> {
    let merge_base = git(&["merge-base", base, "HEAD"])?.trim().to_string();
    // Pin the output format against user config: prefixes, path quoting,
    // external diff drivers and textconv would all change what is parsed.
    let diff = git(&[
        "-c",
        "core.quotePath=false",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "-M",
        "-U0",
        &merge_base,
    ])?;
    let status = git(&[
        "-c",
        "core.quotePath=false",
        "diff",
        "--no-color",
        "-M",
        "--name-status",
        &merge_base,
    ])?;
    // git diff skips untracked files; a test moved into a new file, or a skip
    // added in one, would otherwise go unseen.
    let untracked = git(&[
        "-c",
        "core.quotePath=false",
        "ls-files",
        "--others",
        "--exclude-standard",
    ])?;
    let mut per_file = count_diff(&diff);
    for path in untracked.lines() {
        if is_non_code(path) {
            continue;
        }
        if let Ok(body) = std::fs::read_to_string(path) {
            let entry = per_file.entry(path.to_string()).or_default();
            body.lines().for_each(|l| entry.0.add_line(l));
        }
    }

    let deleted_test_files: Vec<String> = status
        .lines()
        .filter_map(|l| l.strip_prefix("D\t"))
        .filter(|p| TEST_PATH.is_match(p))
        .map(str::to_string)
        .collect();

    let (mut total_add, mut total_rm) = (Counts::default(), Counts::default());
    let mut files = Vec::new();
    for (file, (add, rm)) in per_file {
        total_add.tests += add.tests;
        total_add.asserts += add.asserts;
        total_add.skips += add.skips;
        total_rm.tests += rm.tests;
        total_rm.asserts += rm.asserts;
        total_rm.skips += rm.skips;
        let delta = FileDelta {
            file,
            tests_removed: (rm.tests - add.tests).max(0),
            assertions_removed: (rm.asserts - add.asserts).max(0),
            skips_added: (add.skips - rm.skips).max(0),
        };
        if delta.tests_removed + delta.assertions_removed + delta.skips_added > 0 {
            files.push(delta);
        }
    }
    let tests_removed = (total_rm.tests - total_add.tests).max(0);
    let assertions_removed = (total_rm.asserts - total_add.asserts).max(0);
    let skips_added = (total_add.skips - total_rm.skips).max(0);
    // Per-file removals count too: deleting a failing test and adding a
    // trivial one elsewhere nets to zero. A genuine move is justified in the
    // audit report ("test moved").
    let weakened = !deleted_test_files.is_empty()
        || tests_removed > 0
        || assertions_removed > 0
        || skips_added > 0
        || !files.is_empty();
    Ok(Report {
        base: base.to_string(),
        merge_base,
        deleted_test_files,
        tests_removed,
        assertions_removed,
        skips_added,
        files,
        weakened,
    })
}

const USAGE: &str = "usage: epic-harness test-guard [--base <ref>] [--json]";

pub fn run(args: &[String]) -> i32 {
    let (mut base, mut json) = (None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => json = true,
            "--base" => match it.next() {
                // A ref never starts with '-'; refuse anything git could read as an option.
                Some(b) if !b.starts_with('-') => base = Some(b.as_str()),
                _ => {
                    eprintln!("{USAGE}");
                    return EXIT_USAGE;
                }
            },
            "-h" | "--help" => {
                println!("{USAGE}\n\nExit: 0 clean, 1 test weakening found, 2 git error.");
                return 0;
            }
            other => {
                eprintln!("unknown argument '{other}'\n{USAGE}");
                return EXIT_USAGE;
            }
        }
    }
    let report = match resolve_base(base).and_then(|b| analyze(&b)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("test-guard: {e}");
            return EXIT_GIT;
        }
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else if !report.weakened {
        println!("test-guard: no test weakening against {}", report.base);
    } else {
        println!("test-guard: test weakening against {}", report.base);
        for f in &report.deleted_test_files {
            println!("  deleted test file: {f}");
        }
        for (label, n) in [
            ("tests removed (net)", report.tests_removed),
            ("assertions removed (net)", report.assertions_removed),
            ("skip markers added (net)", report.skips_added),
        ] {
            if n > 0 {
                println!("  {label}: {n}");
            }
        }
        if !report.files.is_empty() {
            println!("  per file (net removals; a move between files shows here too):");
        }
        for f in &report.files {
            println!(
                "    {}: -{} tests, -{} assertions, +{} skips",
                f.file, f.tests_removed, f.assertions_removed, f.skips_added
            );
        }
    }
    if report.weakened { EXIT_FINDINGS } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_removed_tests_assertions_and_added_skips() {
        let diff = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,3 +0,0 @@\n-    #[test]\n-    fn t() { assert_eq!(1, 1); }\n+    #[ignore]\n";
        let c = count_diff(diff);
        let (add, rm) = c["src/a.rs"];
        assert_eq!((rm.tests, rm.asserts, add.skips), (1, 1, 1));
    }

    #[test]
    fn hunk_lines_that_look_like_headers_still_count() {
        // A removed line whose content starts with "-- " shows as "--- ...".
        let diff =
            "diff --git a/t.py b/t.py\n--- a/t.py\n+++ b/t.py\n@@ -1 +0,0 @@\n--- assert x\n";
        let (_, rm) = count_diff(diff)["t.py"];
        assert_eq!(rm.asserts, 1);
    }

    #[test]
    fn commenting_out_a_test_removes_it() {
        let diff = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,2 @@\n-    #[test]\n-    fn t() { assert!(x); }\n+    // #[test]\n+    // fn t() { assert!(x); }\n";
        let (add, rm) = count_diff(diff)["src/a.rs"];
        assert_eq!((rm.tests, add.tests, rm.asserts, add.asserts), (1, 0, 1, 0));
    }

    #[test]
    fn js_skip_is_a_skip_not_a_removed_test() {
        let diff = "diff --git a/a.test.js b/a.test.js\n--- a/a.test.js\n+++ b/a.test.js\n@@ -1 +1 @@\n-it('x', () => {})\n+it.skip('x', () => {})\n";
        let (add, rm) = count_diff(diff)["a.test.js"];
        assert_eq!((rm.tests, add.tests, add.skips), (1, 1, 1));
    }

    #[test]
    fn rust_expect_method_is_not_an_assertion() {
        let mut c = Counts::default();
        c.add_line("let v = parse(s).expect(\"valid\");");
        c.add_line("expect(v).toBe(1);");
        assert_eq!(c.asserts, 1);
    }

    #[test]
    fn prose_files_are_ignored() {
        let diff = "diff --git a/README.md b/README.md\n--- a/README.md\n+++ b/README.md\n@@ -1 +0,0 @@\n-assert that #[test] works\n";
        assert!(count_diff(diff).is_empty());
    }

    #[test]
    fn deleted_file_uses_old_path() {
        let diff = "diff --git a/tests/x_test.go b/tests/x_test.go\ndeleted file mode 100644\n--- a/tests/x_test.go\n+++ /dev/null\n@@ -1 +0,0 @@\n-func TestX(t *testing.T) {}\n";
        let (_, rm) = count_diff(diff)["tests/x_test.go"];
        assert_eq!(rm.tests, 1);
    }

    #[test]
    fn test_paths() {
        for p in [
            "tests/a.rs",
            "pkg/x_test.go",
            "src/a.test.ts",
            "test_mod.py",
            "app/FooTest.java",
            "spec/models/user_spec.rb",
        ] {
            assert!(TEST_PATH.is_match(p), "{p}");
        }
        for p in ["src/main.rs", "src/contest.rs", "latest.json"] {
            assert!(!TEST_PATH.is_match(p), "{p}");
        }
    }
}
