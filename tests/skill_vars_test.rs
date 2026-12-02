//! Agent-facing instructions must not name the project directory `HARNESS_DIR`:
//! the binary reads that env var as the harness root, so an exported project
//! path sends `epic` subcommands to a nested `projects/{slug}/projects/{slug}/`.

use std::path::Path;

fn scan(dir: &Path, hits: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scan(&path, hits);
        } else if path.extension().is_some_and(|e| e == "md") {
            let text = std::fs::read_to_string(&path).unwrap();
            for (i, line) in text.lines().enumerate() {
                if line.contains("HARNESS_DIR")
                    && !line.contains("Never name this variable `HARNESS_DIR`")
                {
                    hits.push(format!("{}:{}", path.display(), i + 1));
                }
            }
        }
    }
}

#[test]
fn agent_instructions_use_epic_project_dir() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut hits = Vec::new();
    for dir in ["skills", "integrations", "registry/rules"] {
        scan(&root.join(dir), &mut hits);
    }
    assert!(
        hits.is_empty(),
        "use EPIC_PROJECT_DIR, not HARNESS_DIR: {hits:#?}"
    );
}
