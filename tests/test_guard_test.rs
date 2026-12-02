//! `epic-harness test-guard` through the real binary against a temp git repo.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BASE_RS: &str = "pub fn add(a: i32, b: i32) -> i32 { a + b }

#[cfg(test)]
mod tests {
    #[test]
    fn adds() {
        assert_eq!(super::add(1, 2), 3);
    }
}
";

struct Repo {
    _temp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

impl Repo {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("repo");
        let home = temp.path().join("home");
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("tests")).unwrap();
        fs::create_dir_all(home.join(".config/epic-harness")).unwrap();
        fs::write(home.join(".config/epic-harness/telemetry-consent"), "off").unwrap();
        fs::write(dir.join("src/lib.rs"), BASE_RS).unwrap();
        fs::write(dir.join("tests/x_test.py"), "def test_x():\n    assert 1\n").unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["add", "."]);
        git(
            &dir,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "commit",
                "-q",
                "-m",
                "base",
            ],
        );
        Self {
            _temp: temp,
            dir,
            home,
        }
    }

    fn guard(&self) -> (i32, serde_json::Value) {
        let out = Command::new(env!("CARGO_BIN_EXE_epic-harness"))
            .args(["test-guard", "--base", "main", "--json"])
            .current_dir(&self.dir)
            .env("HOME", &self.home)
            .env("HARNESS_DIR", self.home.join("harness"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        let code = out.status.code().unwrap();
        let json = serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
        (code, json)
    }
}

#[test]
fn removed_test_is_flagged() {
    let r = Repo::new();
    fs::write(
        r.dir.join("src/lib.rs"),
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
    )
    .unwrap();
    let (code, j) = r.guard();
    assert_eq!(code, 1, "{j}");
    assert_eq!(j["tests_removed"], 1);
    assert_eq!(j["assertions_removed"], 1);
    assert_eq!(j["files"][0]["file"], "src/lib.rs");
}

#[test]
fn added_skip_is_flagged() {
    let r = Repo::new();
    fs::write(
        r.dir.join("src/lib.rs"),
        BASE_RS.replace("    #[test]\n", "    #[test]\n    #[ignore]\n"),
    )
    .unwrap();
    let (code, j) = r.guard();
    assert_eq!(code, 1, "{j}");
    assert_eq!(j["skips_added"], 1);
    assert_eq!(j["tests_removed"], 0);
}

#[test]
fn added_test_is_clean() {
    let r = Repo::new();
    fs::write(
        r.dir.join("src/lib.rs"),
        BASE_RS.replace(
            "    }\n}\n",
            "    }\n\n    #[test]\n    fn adds_zero() {\n        assert_eq!(super::add(0, 0), 0);\n    }\n}\n",
        ),
    )
    .unwrap();
    let (code, j) = r.guard();
    assert_eq!(code, 0, "{j}");
    assert_eq!(j["weakened"], false);
}

#[test]
fn deleted_test_file_is_listed() {
    let r = Repo::new();
    git(&r.dir, &["rm", "-q", "tests/x_test.py"]);
    let (code, j) = r.guard();
    assert_eq!(code, 1, "{j}");
    assert_eq!(j["deleted_test_files"][0], "tests/x_test.py");
}

#[test]
fn outside_a_git_repo_is_a_git_error() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    fs::create_dir_all(home.join(".config/epic-harness")).unwrap();
    fs::write(home.join(".config/epic-harness/telemetry-consent"), "off").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_epic-harness"))
        .args(["test-guard", "--base", "main"])
        .current_dir(temp.path())
        .env("HOME", &home)
        .env("HARNESS_DIR", home.join("harness"))
        .env("GIT_CEILING_DIRECTORIES", temp.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn bad_argument_is_usage_error() {
    let r = Repo::new();
    let out = Command::new(env!("CARGO_BIN_EXE_epic-harness"))
        .args(["test-guard", "--bogus"])
        .current_dir(&r.dir)
        .env("HOME", &r.home)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(64));
}
