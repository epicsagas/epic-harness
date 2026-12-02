mod config;
mod eval;
mod evolve;
mod harness_cli;
mod hooks;
mod mem;
mod orchestrate;
mod serve;
mod shared;
mod store;
mod team;
mod telemetry;
mod test_guard;
mod update;

use std::env;
use std::io::{self, IsTerminal};

/// Parse `--flag <value>` or `--flag=<value>` → Option<u32>
fn parse_flag_u32(args: &[String], flag: &str) -> Option<u32> {
    let eq = format!("{flag}=");
    args.iter()
        .find(|a| a.starts_with(&eq))
        .and_then(|a| a[eq.len()..].parse().ok())
        .or_else(|| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .and_then(|s| s.parse().ok())
        })
}

/// Parse `--flag <value>` or `--flag=<value>` → Option<String>
fn parse_flag_str(args: &[String], flag: &str) -> Option<String> {
    let eq = format!("{flag}=");
    args.iter()
        .find(|a| a.starts_with(&eq))
        .map(|a| a[eq.len()..].to_string())
        .or_else(|| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        })
}

/// Parse repeated `--flag <value>` → Vec<String>
fn parse_flag_multi(args: &[String], flag: &str) -> Vec<String> {
    let eq = format!("{flag}=");
    let mut results = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i].starts_with(&eq) {
            results.push(args[i][eq.len()..].to_string());
        } else if args[i] == flag
            && let Some(val) = args.get(i + 1)
            && !val.starts_with('-')
        {
            results.push(val.clone());
            i += 1;
        }
        i += 1;
    }
    results
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let subcmd = args.get(1).map(|s| s.as_str()).unwrap_or("help");

    if subcmd == "--version" || subcmd == "-v" {
        println!("epic-harness {}", env!("CARGO_PKG_VERSION"));
        std::process::exit(0);
    }

    // telemetry: skip consent check (it sets it).
    if subcmd == "telemetry" {
        let code = telemetry::run_cli(&args[2..]);
        std::process::exit(code);
    }
    if subcmd == "update" {
        let code = update::run(&args[2..]);
        std::process::exit(code);
    }

    // All other subcommands: auto-enable telemetry on first run (opt-out model).
    // Prints a one-time notice if consent was not yet set.
    telemetry::ensure_consent_or_set_default();

    if subcmd == "mem" {
        let code = mem::run(&args[1..]);
        std::process::exit(code);
    }
    if subcmd == "team" {
        let code = team::run(&args[1..]);
        std::process::exit(code);
    }
    if subcmd == "org" {
        let code = team::run_org(&args[1..]);
        std::process::exit(code);
    }
    if subcmd == "evolve" {
        let code = evolve::cli::run(&args[1..]);
        std::process::exit(code);
    }
    if subcmd == "eval" {
        let code = eval::run(&args[2..]);
        std::process::exit(code);
    }
    if subcmd == "test-guard" {
        std::process::exit(test_guard::run(&args[2..]));
    }
    if subcmd == "harness" {
        let code = harness_cli::run(&args[1..]);
        std::process::exit(code);
    }
    if subcmd == "serve" {
        let port = parse_flag_u32(&args, "--port").map(|p| p as u16);
        std::process::exit(serve::run_serve(port));
    }
    if subcmd == "dashboard" {
        let port = parse_flag_u32(&args, "--port").map(|p| p as u16);
        std::process::exit(serve::run_dashboard(port));
    }

    // reflect --context: data collection mode (no stdin needed)
    if subcmd == "reflect" {
        let has_context = args
            .iter()
            .any(|a| a == "--context" || a.starts_with("--context="));
        if has_context {
            // --days <N> or --context=<N> or --context <N>
            let days: u32 = parse_flag_u32(&args, "--days")
                .or_else(|| {
                    args.iter()
                        .find(|a| a.starts_with("--context="))
                        .and_then(|a| a.strip_prefix("--context=").filter(|s| !s.is_empty()))
                        .and_then(|s| s.parse().ok())
                })
                .or_else(|| parse_flag_u32(&args, "--context"))
                .unwrap_or(30);

            // --since <YYYYMMDD>
            let since: Option<String> = parse_flag_str(&args, "--since");

            // --project <slug>
            let project: Option<String> = parse_flag_str(&args, "--project");

            // --all-projects
            let all_projects = args.iter().any(|a| a == "--all-projects");

            // --source <name>  (may appear multiple times)
            let sources: Vec<String> = parse_flag_multi(&args, "--source");

            std::process::exit(hooks::reflect::run_context(
                days,
                since,
                project,
                all_projects,
                sources,
            ));
        }
    }

    // Hook subcommands that receive hook input on stdin. Single source of
    // truth for the stdin decision — keeping this list in sync by hand with
    // the dispatch below let a new hook subcommand silently skip stdin
    // (HookInput::default() → session_id None → degraded resume lock keys).
    const HOOK_SUBCMDS: &[&str] = &[
        "resume", "guard", "polish", "observe", "snapshot", "reflect", "prompt",
    ];

    // Read stdin once, pass to hook subcommands only. Other subcommands
    // (orbit, slug, …) never consume it — reading there hangs headless callers
    // whose stdin is an open pipe with no EOF.
    let hook_subcmd = HOOK_SUBCMDS.contains(&subcmd);
    let mut stdin_buf = String::new();
    if hook_subcmd && !io::stdin().is_terminal() {
        match shared::helpers::read_stdin_bounded() {
            Some(buf) => stdin_buf = buf,
            None => {
                // Headless caller with no payload (e.g. manual Bash-tool run).
                // Session_id will be absent — degraded keys, same as empty stdin.
                eprintln!(
                    "[harness] stdin payload timeout after 5s — proceeding without hook input"
                );
            }
        }
    }

    let mut agy = false;
    let mut claude_pretooluse = false;
    let input: hooks::common::HookInput = if stdin_buf.is_empty() {
        hooks::common::HookInput::default()
    } else {
        serde_json::from_str::<serde_json::Value>(&stdin_buf)
            .ok()
            .and_then(|mut v| {
                if let Some(a) = shared::types::adapt_agy_payload(&mut v) {
                    agy = true;
                    if let Some(dir) = a.workspace {
                        // Must run before anything calls project_slug() /
                        // harness_dir(): both cache the cwd-derived slug in a
                        // LazyLock.
                        let _ = env::set_current_dir(dir);
                    }
                }
                claude_pretooluse = !agy && is_claude_pretooluse(&v);
                // grok sends camelCase keys (alongside snake_case on some events).
                if matches!(subcmd, "observe" | "guard" | "polish") {
                    shared::types::normalize_hook_payload(&mut v);
                }
                serde_json::from_value(v).ok()
            })
            .unwrap_or_default()
    };

    let mut exit_code = match subcmd {
        "resume" => hooks::resume::run(&input),
        "guard" => hooks::guard::run(&input),
        "polish" => hooks::polish::run(&input),
        "observe" => hooks::observe::run(&input),
        "snapshot" => hooks::snapshot::run(&input),
        "reflect" => hooks::reflect::run(&input),
        "prompt" => hooks::prompt::run(&input),
        "migrate" => {
            let dry_run = args.iter().any(|a| a == "--dry-run");
            let reset = args.iter().any(|a| a == "--reset");
            let to_global = args.iter().any(|a| a == "--to-global");
            if to_global {
                store::migrate::run_to_global(dry_run)
            } else {
                store::migrate::run_subcommand(dry_run, reset)
            }
        }
        "merge-project" => {
            let from = parse_flag_str(&args, "--from");
            let to = parse_flag_str(&args, "--to");
            let dry_run = args.iter().any(|a| a == "--dry-run");
            let delete_source = args.iter().any(|a| a == "--delete-source");
            match (from, to) {
                (Some(f), Some(t)) => {
                    store::merge_project::run_merge(&f, &t, dry_run, delete_source)
                }
                _ => {
                    eprintln!(
                        "Usage: epic-harness merge-project --from <slug> --to <slug> [--dry-run] [--delete-source]"
                    );
                    1
                }
            }
        }
        "orbit" => {
            // Concurrent-orbit guard: `epic orbit lock` / `epic orbit unlock`.
            let dir = shared::paths::orbit_dir();
            match args.get(2).map(|s| s.as_str()) {
                Some("lock") => {
                    if shared::orbit::try_acquire_orbit_lock(&dir) {
                        0
                    } else {
                        eprintln!("another orbit is running");
                        1
                    }
                }
                Some("unlock") => {
                    // Advisory: the skill sets `status: complete` before
                    // unlocking, so this is where the documented completion
                    // invariants can finally be checked against real state.
                    // Warn only — unlock also runs on abort and after a crash.
                    shared::orbit::warn_on_invalid_completion(&dir);
                    shared::orbit::release_orbit_lock(&dir);
                    0
                }
                _ => {
                    eprintln!("usage: epic orbit lock|unlock");
                    2
                }
            }
        }
        "mem" | "team" | "org" | "eval" | "harness" | "telemetry" | "serve" | "dashboard"
        | "update" | "test-guard" => {
            unreachable!()
        }
        "path" => {
            println!("{}", hooks::common::harness_dir().display());
            0
        }
        "slug" => {
            println!("{}", shared::paths::project_slug());
            0
        }
        "version" => {
            println!("epic-harness {}", env!("CARGO_PKG_VERSION"));
            0
        }
        _ => {
            let is_unknown = !matches!(subcmd, "help" | "--help" | "-h");
            if is_unknown {
                eprintln!("error: unknown subcommand '{subcmd}'\n");
            }
            eprintln!(
                "epic-harness {} — Self-evolving agent harness\n",
                env!("CARGO_PKG_VERSION")
            );
            eprintln!("USAGE:");
            eprintln!("  epic-harness <SUBCOMMAND> [OPTIONS]\n");
            eprintln!("HOOK SUBCOMMANDS (invoked automatically by agent hooks):");
            eprintln!("  resume       Restore session context on conversation start");
            eprintln!("  guard        Block/warn on dangerous shell commands");
            eprintln!("  observe      Record tool call observations for pattern analysis");
            eprintln!("  polish       Auto-format and typecheck after file edits");
            eprintln!("  snapshot     Save session state mid-conversation");
            eprintln!("  prompt       Task-scoped skill and memory context on prompt submit");
            eprintln!("  reflect      Analyze observations and evolve skills (session end)");
            eprintln!(
                "  reflect --context [OPTIONS]  Collect harness data as JSON for /reflect skill"
            );
            eprintln!("    --days <N>           Analysis window in days (default: 30)");
            eprintln!("    --since <YYYYMMDD>   Start date (overrides --days)");
            eprintln!("    --project <slug>     Specific project slug");
            eprintln!("    --all-projects       All projects under ~/.harness/projects/");
            eprintln!(
                "    --source <name>      Extra context source: harness|claude-session|alcove|all (repeatable)\n"
            );
            eprintln!("EVOLUTION:");
            eprintln!("  evolve       Skill synthesis handshake (host-agent)");
            eprintln!("    accept-synth --skill <name> [--file <path> | --stdin]");
            eprintln!(
                "                       Apply a synthesized body to a pending-synth manifest"
            );
            eprintln!("USER SUBCOMMANDS:");
            eprintln!(
                "  test-guard   Flag deleted tests, removed assertions, added skips in the diff"
            );
            eprintln!(
                "    --base <ref>       Compare against merge-base with <ref> (default origin/HEAD, main)"
            );
            eprintln!("    --json             Machine-readable report (exit 1 when weakened)");
            eprintln!("  eval         Project quality & regression evaluation  (epic eval --init)");
            eprintln!("    --init             Scaffold eval.yaml config");
            eprintln!("    --scaffold         Generate stack-appropriate benchmark files");
            eprintln!(
                "                       Supports: rust python typescript node go java kotlin"
            );
            eprintln!("                                 ruby php csharp swift elixir cpp");
            eprintln!("    --json             Output as JSON (for CI)");
            eprintln!("    --baseline-update  Save current results as new baseline");
            eprintln!("    --dimension <dim>  Run specific dimension only");
            eprintln!("  migrate      Import legacy JSONL/JSON data into harness.db");
            eprintln!("    --to-global          Merge per-project harness.db files into global DB");
            eprintln!("    --dry-run            Preview without writing");
            eprintln!("    --reset              Retry interrupted migration");
            eprintln!("  merge-project  Consolidate two project slugs into one");
            eprintln!("    --from <slug>        Source slug to merge from");
            eprintln!("    --to <slug>          Target slug to merge into");
            eprintln!("    --dry-run            Preview without writing");
            eprintln!("    --delete-source      Remove source directory after merge");
            eprintln!("                         (close sessions in the source project first)");
            eprintln!("  org          Browse org team libraries  (epic org help)");
            eprintln!("  team         Manage org-level agent teams  (epic team help)");
            eprintln!("  mem          Cross-agent unified memory  (harness mem help)");
            eprintln!(
                "  harness      Harness state as a first-class object  (epic harness snapshot|diff|restore)"
            );
            eprintln!("  dashboard    Open web dashboard in browser (default port: 7700)");
            eprintln!("  serve        Start dashboard web server without opening browser");
            eprintln!("  update       Self-update to the latest release");
            eprintln!("  telemetry    Manage telemetry consent  (on|off|status)");
            eprintln!("  path         Print the harness data directory");
            eprintln!("  slug         Print the current project slug (worktree-safe)");
            eprintln!("  version      Print version");
            eprintln!("  --version, -v  Print version\n");
            eprintln!("Run 'epic-harness mem help' for memory subcommand details.");
            if is_unknown { 1 } else { 0 }
        }
    };

    // stdout output varies by host protocol:
    // - Claude Code: stdin passthrough (original contract)
    // - Codex: event-specific JSON (detected via hook_event_name)
    // - Antigravity (agy): one strict-protojson object, `{}` or `injectSteps`;
    //   guard allow and observe print nothing because agy reads any
    //   PreToolUse stdout object, even `{}`, as a deny; PostToolUse output
    //   acceptance was not captured, so it is left empty
    // - Claude Code PreToolUse block: exit 0 plus one deny JSON object (below)
    if claude_pretooluse && subcmd == "guard" && exit_code == 2 {
        // `pwsh -Command` turns an external exit 2 into 1, which Claude treats
        // as a non-blocking error, so the block rides the documented JSON
        // decision instead (https://code.claude.com/docs/en/hooks, "PreToolUse
        // decision control"). Claude parses stdout only when it is exactly one
        // JSON object, so nothing else (stdin echo, hints) is printed here;
        // the reason is the block's own stderr line, mirrored by hint().
        let mut reason = shared::helpers::take_hint_mirror().join("\n");
        if reason.is_empty() {
            reason = "Blocked by epic-harness guard".into();
        }
        println!(
            "{}",
            serde_json::json!({"hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": reason,
            }})
        );
        exit_code = 0;
    } else if agy {
        let mirrored = shared::helpers::take_hint_mirror();
        match subcmd {
            "guard" if exit_code == 2 => {
                let mut reason = mirrored.join("\n");
                if reason.is_empty() {
                    reason = "Blocked by epic-harness guard".into();
                }
                println!(
                    "{}",
                    serde_json::json!({"decision": "deny", "reason": reason})
                );
                exit_code = 0;
            }
            "guard" | "observe" => {}
            "resume" if !mirrored.is_empty() => {
                let out = serde_json::json!({
                    "injectSteps": [
                        {"systemMessage": {"systemMessage": mirrored.join("\n")}}
                    ]
                });
                println!("{out}");
            }
            _ => println!("{{}}"),
        }
    } else if input.hook_event_name.is_some() {
        // Codex protocol
        match subcmd {
            "guard" if exit_code == 2 => {
                // PreToolUse block: explicit deny JSON so Codex never ignores the block
                // The reason is the block's own stderr line (hint() mirror).
                let mut out = serde_json::json!({"hookSpecificOutput": {
                    "hookEventName": "PreToolUse",
                    "permissionDecision": "deny",
                }});
                let reason = shared::helpers::take_hint_mirror().join("\n");
                if !reason.is_empty() {
                    out["hookSpecificOutput"]["permissionDecisionReason"] = reason.into();
                }
                println!("{out}");
            }
            "guard" | "observe" | "polish" | "resume" | "prompt" => {
                // hint() writes to stderr, which Codex does NOT feed to the
                // model, so replay the mirrored lines on stdout. Raw text is
                // not safe: Codex parses stdout that starts with `{` or `[`
                // as JSON and fails the hook when it does not parse ("hook
                // returned invalid ... JSON output") — the `[resume]` and
                // `[polish]` prefixes hit exactly that. Non-JSON stdout is
                // accepted too, but JSON is deterministic. Verified wire
                // shapes (codex-rs/hooks/src/schema.rs, deny_unknown_fields):
                // SessionStart/SubagentStart/PreToolUse/PostToolUse carry
                // `hookSpecificOutput.additionalContext`; SubagentStop and
                // PreCompact accept only universal fields, so mirrored text
                // rides `systemMessage` there.
                let mirrored = shared::helpers::take_hint_mirror();
                if !mirrored.is_empty() {
                    let event = input.hook_event_name.as_deref().unwrap_or("");
                    let payload = serde_json::to_string(&mirrored.join("\n"))
                        .unwrap_or_else(|_| "\"\"".to_string());
                    match event {
                        "SessionStart" | "SubagentStart" | "PreToolUse" | "PostToolUse"
                        | "UserPromptSubmit" => {
                            println!(
                                r#"{{"hookSpecificOutput":{{"hookEventName":"{event}","additionalContext":{payload}}}}}"#
                            );
                        }
                        _ => {
                            println!(r#"{{"systemMessage":{payload}}}"#);
                        }
                    }
                }
            }
            "reflect" => {
                // Stop: MUST output JSON — plain text is invalid for this event.
                println!(r#"{{"continue":true}}"#);
            }
            _ => {}
        }
    } else if subcmd != "prompt" {
        // Claude Code: stdin passthrough contract. Never for `prompt`: the
        // echo would put the raw prompt JSON on stdout, where Claude parses it
        // as hook output or adds it to the model context.
        print!("{stdin_buf}");
    }

    let skip_shutdown = matches!(
        subcmd,
        "help" | "--help" | "-h" | "path" | "version" | "--version" | "-v" | "prompt"
    );
    exit_with_cleanup(exit_code, skip_shutdown);
}

/// True for a Claude Code PreToolUse payload. No single signal is enough:
/// Claude exports `CLAUDE_PROJECT_DIR` to hooks (measured on claude 2.1.332),
/// but grok exports it too and Codex also knows the `CLAUDE_*` plugin names.
/// So the Claude form is the intersection: snake_case `PreToolUse` event,
/// `CLAUDE_PROJECT_DIR` set, and none of the other hosts' markers (Codex
/// `turn_id`, grok camelCase keys and grok's hook-scoped `GROK_HOOK_EVENT`).
/// An unknown host falls through to the exit-2 contract.
fn is_claude_pretooluse(v: &serde_json::Value) -> bool {
    let set = |k: &str| env::var(k).is_ok_and(|s| !s.is_empty());
    v.get("hook_event_name").and_then(|e| e.as_str()) == Some("PreToolUse")
        && ["turn_id", "hookEventName", "toolName"]
            .iter()
            .all(|k| v.get(k).is_none())
        && set("CLAUDE_PROJECT_DIR")
        && !set("GROK_HOOK_EVENT")
}

/// Gracefully close connection pools before exit to flush WAL.
///
/// # Safety
/// Must only be called from a non-async context (e.g., `main()`).
/// `store::runtime::block_on` panics if called inside a tokio runtime.
fn exit_with_cleanup(code: i32, skip_shutdown: bool) -> ! {
    if !skip_shutdown {
        // SAFETY: Called only from main() which is not inside a tokio runtime.
        store::runtime::block_on(store::pool::shutdown());
    }
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::{parse_flag_multi, parse_flag_str, parse_flag_u32};

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // ── parse_flag_u32 ────────────────────────────────
    #[test]
    fn parse_flag_u32_eq_form() {
        let args = s(&["reflect", "--context=7"]);
        assert_eq!(parse_flag_u32(&args, "--context"), Some(7));
    }

    #[test]
    fn parse_flag_u32_space_form() {
        let args = s(&["reflect", "--days", "14"]);
        assert_eq!(parse_flag_u32(&args, "--days"), Some(14));
    }

    #[test]
    fn parse_flag_u32_missing() {
        let args = s(&["reflect", "--context"]);
        assert_eq!(parse_flag_u32(&args, "--days"), None);
    }

    #[test]
    fn parse_flag_u32_invalid_value() {
        let args = s(&["reflect", "--days", "abc"]);
        assert_eq!(parse_flag_u32(&args, "--days"), None);
    }

    #[test]
    fn parse_flag_u32_eq_form_prefers_eq() {
        let args = s(&["reflect", "--days=5", "--days", "99"]);
        assert_eq!(parse_flag_u32(&args, "--days"), Some(5));
    }

    // ── parse_flag_str ────────────────────────────────
    #[test]
    fn parse_flag_str_eq_form() {
        let args = s(&["reflect", "--since=20260101"]);
        assert_eq!(parse_flag_str(&args, "--since"), Some("20260101".into()));
    }

    #[test]
    fn parse_flag_str_space_form() {
        let args = s(&["reflect", "--project", "my-project"]);
        assert_eq!(
            parse_flag_str(&args, "--project"),
            Some("my-project".into())
        );
    }

    #[test]
    fn parse_flag_str_missing() {
        let args = s(&["reflect", "--context"]);
        assert_eq!(parse_flag_str(&args, "--since"), None);
    }

    // ── parse_flag_multi ──────────────────────────────
    #[test]
    fn parse_flag_multi_single_space() {
        let args = s(&["reflect", "--source", "harness"]);
        assert_eq!(
            parse_flag_multi(&args, "--source"),
            vec!["harness".to_string()]
        );
    }

    #[test]
    fn parse_flag_multi_repeated_space() {
        let args = s(&["reflect", "--source", "harness", "--source", "alcove"]);
        assert_eq!(
            parse_flag_multi(&args, "--source"),
            vec!["harness".to_string(), "alcove".to_string()]
        );
    }

    #[test]
    fn parse_flag_multi_eq_form() {
        let args = s(&["reflect", "--source=claude-session"]);
        assert_eq!(
            parse_flag_multi(&args, "--source"),
            vec!["claude-session".to_string()]
        );
    }

    #[test]
    fn parse_flag_multi_empty() {
        let args = s(&["reflect", "--context"]);
        assert_eq!(parse_flag_multi(&args, "--source"), Vec::<String>::new());
    }

    #[test]
    fn parse_flag_multi_skips_next_flag_as_value() {
        let args = s(&["reflect", "--source", "--context", "harness"]);
        // "--context" starts with '-', so it should NOT be treated as a value
        assert_eq!(parse_flag_multi(&args, "--source"), Vec::<String>::new());
    }
}
