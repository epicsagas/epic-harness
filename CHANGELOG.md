# Changelog

All notable changes to epic-harness will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

Thanks to @Tomauskasz for co-authoring the fixes in #424, #425, #426 and #428.

Project data for a separate git dir, a submodule or a checkout with a symlinked `.git` is now filed under a new slug (a separate git dir is named after its git dir, so `backing.git` becomes `backing`, and each submodule uses its own name). Normal repos and linked worktrees keep their slug. Nothing is moved or merged automatically, so such a project does not see its old data until you act: on session start a line on stderr names the old slug and the command `epic-harness merge-project --from <old> --to <new>`. Run it only if the old directory holds just this project, because every submodule shared one directory before and merging copies the other submodules' data too. To silence the line, create an empty `.legacy-slug-ack` file in the new project directory. (#424)

Scripts and clients of the memory edge API must change: `POST /api/edges` now returns `{"source","target","relation"}` instead of `{"edge_id"}`, and `DELETE /api/edges/{id}` is gone in favor of `DELETE /api/edges?source=<uuid>&target=<uuid>&relation=<text>`. See the Changed section. (#425)

### Added
- **Independent verdicts in the evolution score**: `epic-harness evolve record-verdict --source <audit|behavior|eval|ci> --result <pass|warn|fail> [--note TEXT]` appends to `verdicts.jsonl` in the project directory (results are case-insensitive, notes are cut to 200 characters). The next reflect round that analyzes observations claims pending verdicts once and logs them to `verdicts.consumed.jsonl` and sets the session score to `(1 - w) * tool score + w * verdict mean` (pass 1, warn 0.5, fail 0), before stagnation and skill attribution read it. The verdict mean is weighted by source (ci, eval and behavior 1.0; audit, an LLM reviewer, 0.5) and `w` is `[scoring] verdict_weight` (default 0.5, clamped to 0..1, 0 turns it off) times the largest source weight present, so an audit-only session moves half as far as one with a CI verdict. Sessions without verdicts score as before. The audit, eval and ship skills record their verdicts.
- **`epic-harness test-guard [--base <ref>] [--json]`**: diffs the working tree against the merge-base of the base ref (default `origin/HEAD`, then `main`, `master`) and reports deleted test files plus net removed test definitions, net removed assertions and net added skip markers (Rust, Python, Go, JS/TS, Java/Kotlin, Swift, Ruby patterns; commented-out code counts as removed; untracked files are included). A removal in any one file is reported even when another file adds a test, so a move needs a stated reason. It counts patterns, not what an assertion checks: `assert!(true)` in place of a real assertion passes. Exit 0 clean, 1 findings, 2 git error, 64 usage (including a `--base` starting with `-`). `audit:test` runs it and fails on findings that have no stated reason.
- **`audit:behavior` runtime probe**: a fourth audit mode runs the built artifact (Playwright for web UI, `curl` for HTTP, scenario runs for CLIs, examples for libraries), probes each acceptance criterion with a fixed seed, clock and temp HOME, saves evidence under `$HARNESS_DIR/evidence/{goal_slug}/`, and reports PASS, WARN, FAIL or N/A with a reason.
- **Read-only evaluator agents (Claude Code)**: the plugin ships `epic:reviewer` (Read, Grep, Glob) for static audit modes and `epic:prober` (Read, Grep, Glob, Bash) for test and behavior modes, so the static graders have no way to edit the change and the prober has no Edit or Write tool (its Bash is limited by its instructions only). Other hosts get the restriction as the first line of each mode prompt.
- **Legibility guidance in tdd and debug**: inject seeds and clocks, compare snapshot or golden files, drive logic headlessly, record text profiles, and make flaky or visual failures replayable before forming hypotheses.
- **Opt-in prompt hook for task-scoped recall (Claude Code only)**: a `UserPromptSubmit` hook that adds matching static skill guidance and matching project memory to the prompt context. It is off unless `[prompt] enabled = true` is set in `config.toml`, and while disabled it prints nothing and does not open the database. Memory is read in a new read-only mode that never writes `memory.db` (no access counts, no `accessed_at`). The output stays within `max_chars` (default 1500) and a time cap (`timeout_ms`, default 250) and fails open, and the raw prompt is never written to stdout or the dispatch log. Codex is not registered yet. ADR 0008 supersedes decision 1 of ADR 0003 for opt-in use. (#435)
- **Eval performance gate on a measured metric**: set `dimensions.performance.extra.metric` to a top-level numeric key in the command's strict JSON stdout (lower is better unless `better: higher`). The command runs `trials` times (default 3), and the median is compared with the baseline using `max_regression_pct`, which is required when `metric` is set. A regression, a missing or non-numeric metric, output that is not strict JSON (for example Python's `NaN`), a failed trial or an invalid config is FAIL with an explicit `details.metric.status`, and a metric regression stays FAIL even with `fail_on_regression: false`. Without a baseline the status says nothing was compared. Configs without `metric` behave as before, and `--baseline-update` is not guarded. The warning for `max_regression_pct` without `metric` now says to set `metric` or remove the key, and a second warning covers `better` and `trials` without `metric`. See ADR 0007, which supersedes decision 7 of ADR 0001. (#433)
- **Antigravity (agy) runs guard, observe and reflect**: guard checks each `run_command` shell call before it runs and a blocked command reaches the model as a deny reason; observe records every tool call; reflect runs when a turn ends, so agy sessions now feed scoring, pattern detection and skill evolution. Only the command and the file path of a tool call are stored. agy gives hooks no exit code, so a shell command that exits non-zero is recorded as a success; tool errors such as a missing file are recorded as failures. When `epic` is missing, too old or crashes, the hook launcher allows the command instead of blocking every shell call. Update the binary together with the plugin: an older `epic` ignores agy tool calls in guard and records them as tool `unknown` without a result. (#437, #432)
- **Agent spawn gate on Claude Code**: a synchronous `PreToolUse` guard on `Agent` refuses spawns that `/intervene pause` or `cancel` covers, using the deny decision, and the reason names the `/intervene resume ...` command that lifts the block and when it expires on its own. A block holds only while its run is live (activity in the last 2 hours) and a directive only counts for the run it was written in, so a stale pause or cancel from an earlier run never blocks later spawns or Edit/Write. The first spawn after a complete, aborted or idle run starts a new run instead of reopening it, so the dashboard no longer lists the previous run's agents. Codex cannot block a spawn, so there a cancel lasts until the next subagent start. A spawn issued inside a subagent is identified by its own prompt, not by the id of the subagent that issued it, which Claude Code puts in the payload. (#436, #440, #434)

### Changed
- **Verdicts the binary did not check count half**: each verdict now carries `verified`. `epic eval` records its own Overall verdict as verified (SKIPPED records nothing), so the eval skill no longer types one, and `evolve record-verdict --source ci --pr <url|number>` reads the PR's checks with `gh pr view --json statusCheckRollup` and records pass or fail as verified, with a typed `--result` that disagrees ignored and reported. It refuses (exit 6) when the PR head is not the local `HEAD`, when checks are unfinished, cancelled, stale, awaiting maintainer approval or absent, or when `gh` fails; a re-run check counts by its latest attempt. A single-dimension `epic eval` records nothing. Every result typed with `--result` (audit, behavior, and ci or eval without the binary's check) counts 0.5 in the blend, replacing the per-source weights in which ci, eval and behavior claims counted fully. Ledger lines written before this change read as unverified. This stops over-reporting through the CLI; an agent that edits `verdicts.jsonl` directly is not detected.
- **Evolution trend and rollback ignore session noise**: trend (`improving`/`declining`) and the epoch class count a slope only when it exceeds 2 standard errors over at least 3 sessions, so a noisy flat series reads as `stable`. Stagnation rollback compares the recent level (current plus the previous `stagnation_rolling_window - 1` sessions) with a fixed anchor (the mean of the epoch's first `stagnation_rolling_window` sessions) and needs a drop above `max(rollback_degradation, 2 x the anchor's stddev)`; one bad session, or a plateau after a lucky first session, no longer rolls evolved skills back.
- **Memory edges are identified by source, target and relation**: `POST /api/edges` returns 201 with the stored `{"source","target","relation"}`. `DELETE /api/edges/{id}` is removed; use `DELETE /api/edges?source=<uuid>&target=<uuid>&relation=<text>`, which returns 200 `{"deleted":{...}}`, 400 on missing or invalid input, and 404 when no row matches, and is covered by the same-origin write guard. A missing, empty or whitespace-only relation is stored as `related` (also for `mem link`), so every POST response can be passed to DELETE. `mem link` prints `{"source","target","relation"}`, truncates `--relation` to 64 characters like the API, and notes on stderr that `--weight` is not stored. The desktop app's `create_edge` returns the edge key and `delete_edge(source, target, relation)` replaces `delete_edge(id)`. (#425)
- **Project slug for separate git dirs, submodules and symlinked `.git`**: see the upgrade note above. (#424)
- **`team delete --global` removes the team's tool agent copies**: the Codex, Antigravity, Cursor and OpenCode copies are listed under `This will permanently delete:` and removed after confirmation. A copy directory is skipped with a warning when it is a symlink, resolves outside the tool's agents directory, is empty, or holds anything other than `.md` or `.toml` agent files marked with the team's org. `unlink` and `delete` without `--global` are unchanged. (#426)
- **Claude Code guard blocks use a JSON deny decision**: on a Claude Code PreToolUse hook a guard block now exits 0 and prints one `hookSpecificOutput` object with `permissionDecision: "deny"` and the block message as the reason, because `pwsh -Command` turns exit 2 into a non-blocking 1. Other hosts keep exit 2, and the Codex deny now carries its reason. A real-host check on Windows is still pending. (#428)

### Fixed
- **Skill instructions no longer redirect `epic` subcommands into a nested data directory**: skills and the seeded `HARNESS.md` and rule file told the agent to run `HARNESS_DIR=$(epic path)`, which is the project directory, but the binary reads the `HARNESS_DIR` env var as the harness root. When an agent exported it, `record-verdict`, `reflect` and `orbit lock` wrote to `~/.harness/projects/{slug}/projects/{slug}/`, so verdicts never reached reflect and the orbit lock guarded the wrong place. The skill-level variable is now `EPIC_PROJECT_DIR`, the always-loaded instructions warn against naming it `HARNESS_DIR`, and the `pending_synth.jsonl` path in the orbit and evolve skills points at the project directory instead of a doubled `projects/{slug}/`. The `HARNESS_DIR` env var keeps its meaning. Data already written under a nested `projects/{slug}/projects/{slug}/` is not moved; check it by hand.
- **Claude hook launcher is quoted**: every Claude hook command runs `node "${CLAUDE_PLUGIN_ROOT}/registry/scripts/hooks/run.mjs"`, so a plugin path with spaces or shell metacharacters no longer breaks the command. (#428)
- **Cancelled agents parse**: `/intervene cancel agent-x` wrote a status that made `run.json` fail to parse. `AgentStatus` now has `cancelled`, later observe and post hooks never overwrite it, and the dashboard shows it like failed. (#428)
- **grok guard and polish read camelCase payloads**: payload normalization now also runs for guard and polish, not only observe. (#428)
- **The install bootstrap ignores `epic.cmd` shims on Windows**: only `epic.exe` is accepted, because a `.cmd` shim cannot be run without a shell and its version came back unknown, which skipped the update silently. A skipped `epic.cmd` or `epic.bat` shim is reported. (#430)
- **The install bootstrap never installs after a killed or timed-out version probe**: an unknown version could have downgraded a newer `~/.local/bin` copy. A binary that runs but prints no version installs once per plugin version, so it cannot trigger a download every session. The failed-attempt backoff is unchanged. (#430)
- **MCP rejects non-scalar request ids**: a request whose `id` is an object, array or boolean gets error `-32600` with `id: null`. (#429)
- **Skill attribution counts only injected skills**: `resume` records the skills whose header and at least one body character fit the injection budget, and `reflect` uses that list for the session that wrote it (other sessions fall back to the previous policy). The `Evolved skills injected:` hint lists only those names. (#429)
- **Relative paths that climb out of the project are masked**: paths whose `..` leaves the project, including backslash forms such as `..\..\Users\x`, become `<PATH>` in observations, while `src/../a.rs` stays as written. (#429)
- **The first-run banner prints again**: the check for an existing harness directory now runs before the session lock creates it. (#429)

### Removed
- **`rollback_best_floor`**: the setting could never fire, because the score epoch is migrated before the check. A leftover key in `config.toml` still parses and is ignored. (#429)

### Security
- **SQLite 3.54.1 through `libsqlite3-sys` 0.40 and `sqlx` 0.9.1**: fixes RUSTSEC-2026-0459 (bundled SQLite before 3.54.0). The audit gate no longer ignores that advisory, and a test asserts the runtime engine is at least 3.54.0. (#431)
- **`glib` 0.22 through tauri 2.13**: fixes RUSTSEC-2024-0429 (GHSA-wrw7-89jp-8q8g) in the desktop app's Linux dependency tree. (#138)
- **`serde_json` 1.0.157 and `tiny_http` 0.12.2**: fix RUSTSEC-2026-0649, -0650 and -0659, and RUSTSEC-2026-0729 and -0730.

### Internal
- The existing-epic bootstrap tests in `install.test.mjs` run on Windows too, against a real `epic.exe` stub, and a new Windows-only test checks that a mixed-case `~/.local/bin` on PATH counts as the same directory. (#427)
- Unit tests no longer read the developer's `~/.harness/config.toml`. (#429)
- CI checks the quoted Claude launcher through Git Bash, pwsh and `sh -c` with a plugin root that contains spaces and shell metacharacters. (#428)
- The unused `crossterm` dependency is removed. (#431)
- Dependency updates: cookie 0.18.3 (RUSTSEC-2026-0594, pulled in only by the axum-test dev-dependency, so no shipped binary is affected). (#423)
- Dependency updates: vite 6.4.6 (GHSA-p4f5-76q4-ffq7, dev server only, so no shipped binary is affected).

## [0.9.4] - 2026-11-23

A `memory.db` created by an early build is converted once on the next start. A backup copy (`memory.db.pre-edges-migration-*.bak`, owner-only) is written next to it first; delete it once you are satisfied. Restart a long-running MCP server (`epic mem mcp`) or desktop app from an older build after updating, since it still expects the old table.

### Fixed
- **Knowledge-graph links work on early stores**: a `memory.db` created by an early build kept the old `edges` table (`relation`, `weight`, `ts`), so the graph view was empty in the web dashboard, the desktop app's Memory page failed with `no such column: label`, and links added at session end were silently dropped. The table is now converted on open, inside one transaction, after an owner-only backup; concurrent hooks convert it once. Ingest now reports the first failed link write instead of discarding it. (#418)
- **Desktop app dev mode**: `pnpm app:dev` showed a white screen because a custom fallback rewrote vite's client script to `index.html`, and `tauri dev` restarted cargo hundreds of times because the build rewrote watched files. (#421)

### Security
- **`url` 2.5.9**: fixes RUSTSEC-2026-0592, a stack overflow in `Url::origin()` on nested `blob:` URLs. (#417)

### Internal
- Unit tests no longer read or write the developer's real `~/.harness`; CI runs the suite with an empty `HOME` and fails if anything is written there. The `tsc` cache used by the polish hook now follows `HARNESS_DIR`. (#420)
- Dependency updates: tauri 2.12.7, tauri-build 2.7.5, @tauri-apps/api 2.12.5, axum-test 21.1.0, d3 7.9.2, jsdom 31.0.1.

## [0.9.3] - 2026-11-19

grok projects record failed tool calls from this version on, so their session scores drop once after updating. That drop is the missing failures showing up, not a regression.

### Fixed
- **Antigravity (agy) loads the epic hooks again**: agy rejected the root `hooks.json` as a whole, so no epic hook ran on agy. The file now uses agy's lifecycle format, and a new agy conversation gets the resume context injected through agy's `injectSteps` output, filed under the workspace's project instead of the plugin folder. Resumed conversations (`-c`) get no resume context because agy only fires its start event for new conversations. Guard, observe and reflect on agy follow in #404. (#408)
- **grok tool failures are recorded**: grok reports a failed shell command through its exit code and a missing file through a `FileNotFound` result, and names its tools `run_terminal_command`, `read_file`, `search_replace` and `write_file`. Observe now reads all of these, so grok failures reach scoring, pattern detection and skill seeding instead of counting as successes. (#409)

## [0.9.2] - 2026-11-19

Thanks to @Tomauskasz for the reports and reference PRs behind these fixes.

Failed tool calls are now recorded on Claude Code and grok, so session scores drop once after updating. That drop is the missing failures showing up, not a regression. Scores restart from a new baseline: the evolved-skill backup is refreshed at that point and no stagnation rollback happens until at least 5 sessions have been scored on the new baseline. Failure-driven features (pattern detection, skill seeding, synthesis evidence and opt-in telemetry error sampling) now see Claude Code and grok failures for the first time.

### Fixed
- **Failed tool calls are recorded**: Claude Code and grok send failures to a separate `PostToolUseFailure` hook event that was never registered, so failures were invisible to scoring and skill evolution. The event is now registered and the host's error text is classified and masked; interrupted calls are skipped. (#192)
- **Stagnation rollback no longer wipes skills after the score change**: scores restart in a new epoch, and in that epoch evolved skills roll back only on a real drop from the epoch's best score instead of whenever the best score is below 0.90.
- **Telemetry off means no telemetry files**: the tool-error sampling counter is no longer written when telemetry is off.
- **Live Agents follows the selected project**: `/api/run` and agent status read the selected project's run, and the desktop app reads them through new read-only commands. The desktop app hides the dismiss buttons it cannot perform. (#175, #238)

### Security
- **The plugin bootstrap installs only a pinned, checksum-verified release**: it downloads the archive for the plugin's own version, checks it against the release's `.sha256` file before extracting, and never runs a downloaded install script. Hooks run the plugin-matched binary from `~/.local/bin` by absolute path. When the `epic` on your PATH (Homebrew, cargo, or an older plugin bootstrap in `~/.cargo/bin`) is older than the plugin, the bootstrap installs the verified copy into `~/.local/bin` for the hooks and prints one line on how to update your shell binary; it never modifies or deletes the PATH binary. On Windows, a missing `epic` is now installed on the first session. Downloads time out after 120 s and a failed attempt is retried after an hour. (#223, #225)

## [0.9.1] - 2026-11-17

Thanks to @Tomauskasz for the reports and reference PRs behind these fixes.

Update the desktop app together with the CLI: an older desktop build re-creates the old observation dedup index. 0.9.1 removes it again on the next start without deleting rows, but rows the old build already collapsed stay collapsed.

### Fixed
- **Absolute paths outside the project are fully masked in observations**: paths with spaces, UNC paths, and rooted Windows paths are recorded as `<PATH>` instead of partly unmasked. (#168)
- **Deleting an edge no longer removes a node's edges**: `DELETE /api/edges/{id}` with a node id now returns 404 instead of deleting every edge of that node, and creating an edge in the desktop app works again. Edge identity is still open in #227.
- **`epic team unlink` and `delete` refuse another org's team**: when the local agent files belong to a different org than `--org`, nothing is removed. (#249)
- **Re-running team creation keeps the team type in sync**: a new `--type` is saved to the team config, and without `--type` an existing team keeps its type. (#250)
- **Failures after long command output are detected**: Bash failures are read from stderr first and from both the start and end of long output, and the score now matches the recorded result. (#190)
- **Read calls that use a path field keep their file name**, and destructive `git branch`, `git remote`, `find`, `fd` and BSD `sed -I` commands are no longer treated as read-only. (#191, #193)
- **Host-reported Read, Glob and Grep errors keep their message** in the error snippet instead of an empty one.
- **Orchestration dependency updates no longer lose concurrent changes**: unblocking runs under the run lock, unblocked agents show as pending, failed agents are recorded as failed and still unblock dependents, and a paused or cancelled agent is shown as blocked instead of running. (#245, #246, #241 partial)
- **Skill attribution counts only skills that were injected**: template skills withheld from frontier-class sessions are no longer credited as active. (#208)
- **`reflect --context` evolution stats are real**: pattern frequency, patterns detected, skills generated and stagnation count are filled in; fields with no stored source are null instead of a false zero. (#207)
- **Cold-start presets apply in the first session** instead of the second. (#271)
- **`epic harness snapshot` no longer creates or migrates the database** and rejects unknown flags; `--help` prints usage. (#261)
- **Snapshot diff reports reordered scoring weights**, forked variants get unique ids that keep the parent's shape, and accept-synth reads the reward-hacking flag from the database and refuses when no metrics can be read. (#202, #209, #205)
- **harness-mem MCP server follows JSON-RPC**: invalid input gets an error response, notifications get none, and `ping` is answered. (#235, #236)
- **Memory recall keeps words containing AND, OR or NOT**, such as CORS or ALGORITHM. (#231)
- **Eval commands keep empty and escaped arguments**: an unmatched quote now fails with a clear message instead of running, and `--init --json` and `--scaffold --json` print one valid JSON document. (#201, #199)
- **Desktop app Memory page loads stats, nodes, details and search**: node and edge counters show values, an empty search shows no results, node details open from the keyboard, and the search type filter that did nothing is removed. (#238 partial, #213, #212, #216, #268)
- **Orbit page**: a failed dismissal keeps the row and shows the error, the retry counter shows audit failures, and audit, eval and evolve phases are highlighted. (#215, #267, #281)
- **Settings clears an old error after a successful load**, and the Skills page lists the shipped skills. (#262, #263)
- **Web dashboard orbit list respects the selected project** and keeps legacy pipelines, session snapshots show their details, and session dates show unknown instead of an id. (#279, #214, #175 partial)
- **`make gen-skills` and `make lint-skills` validate the real `skills/` folder** and run in CI. (#280)
- **Release review fixes**: the dedup migration also drops an old index re-created by an older binary, `epic harness snapshot` errors instead of panicking on a Postgres URL, paths wrapped in whitespace, `~user` paths and rooted paths that escape with `..` are masked, and accept-synth refuses when the reward-hacking flag cannot be read.

### Changed
- **Faster hook startup**: the observation dedup migration runs once instead of on every hook process (in a debug-build test with 50,000 observations, a repeated schema init went from about 130 ms to under 5 ms). Repeats of the same command in the same second with a different outcome or project are now kept. Existing databases are migrated once when first opened. (#188)
- **Orbit and ship report CI as BLOCKED when workflows await maintainer approval** instead of "no CI configured". Eval WARN proceeds to ship. (#397)

### Docs
- **Team sync scope documented**: project syncs also copy agents to the global Codex, Antigravity, Cursor and OpenCode agent folders, and unlink does not remove those copies. (#248)
- **Evolution defaults and the orbit mode contract corrected** in README and AGENTS.md, SKIPPED documented in eval reports, and the limitation on install paths containing spaces or `%` documented. (#273, #283, #167, #265)

## [0.9.0] - 2026-11-17

This release also ships every change listed under 0.8.14 and 0.8.15 below. Those versions were tagged but not published separately.

Pipeline changes designed from a literature and practice review (docs/references/research-0.9.0-pipeline.md) and recorded in docs/adr/0001 to 0006. Thanks to @Tomauskasz for the reports and reference PRs behind these changes.

### Changed
- **Eval reports SKIPPED when nothing was measured**: `epic eval` reports `overall_verdict: "SKIPPED"` (exit 0) when no dimension produced a measurement, and the regression dimension reports SKIPPED on a first run with no baseline. Both used to report PASS. Skipped dimensions no longer drag `overall_score` down and are not compared against an old baseline, and `--baseline-update` refuses to save a SKIPPED run. Scripts that only accept `PASS` should also accept `SKIPPED`; orbit records SKIPPED and continues. (#179, #284)
- **`epic eval --dimension regression` measures before comparing**: it now runs the configured checks and benchmarks and can fail. It used to compare nothing and always pass.
- **Session-start memory no longer inflates rankings**: memory shown at session start and in `reflect --context` no longer increases a node's access count, so access frequency reflects only explicit recalls. `epic mem recall` and `epic mem context` accept `--passive` for the same read-only behavior. No per-prompt recall hook is added (ADR 0003).
- **Guard benchmark measures the real guard**: `benchmarks/ab/guard_challenge.py` runs the built `epic-harness guard` binary and adds 46 everyday commands to measure false positives. The README shows the measured native numbers instead of "50/50". (#274)

### Fixed
- **Invalid eval thresholds fail fast**: a regression threshold that is NaN, infinite, or outside 0.0 to 1.0 stops `epic eval` with an error instead of silently disabling the regression gate.
- **Ignored eval option is flagged**: `max_regression_pct` never did anything; `epic eval` warns when it is set and `epic eval --init` no longer writes it. (#275, partial)
- **Late observations are no longer lost**: reflection tracks consumed observations by id in `reflect_cursor.json`, so an observation recorded in the same second as the previous round is analyzed next time instead of being dropped. The old watermark is still read and written for compatibility. (#218)
- **A running orbit blocks a second start even without a lock file**: `epic orbit lock` refuses whenever a fresh running pipeline exists. (#247)
- **Busy agents are not cleaned up early**: orchestration cleanup uses the latest heartbeat, not only the start time, before marking an agent done. (#244, #282)
- **Windows PowerShell state files are read correctly**: pipeline, orchestration, and control files that start with a UTF-8 byte order mark are recognized.
- **Dashboard cross-project status** reads the global opt-in marker.
- **`fail_on_regression: false` is honored**: a regression now reports WARN instead of FAIL when the option is false.
- **Retried backfills no longer double count**: the observation dedup key treats a missing action as empty, so a retried JSONL backfill cannot re-insert rows that reflection would count twice. Existing exact duplicates are collapsed when the database opens.
- **A clock-skewed orbit pipeline no longer blocks orbit**: an `updated_at` more than 5 minutes in the future counts as stale.
- **Read, Glob, and Grep output is not scanned for failure keywords**: a file that prints `Error:`, `Traceback`, or a stack frame is no longer recorded as a runtime error when read. These tools count as failed only when the host reports an error. Completes #144 with the PowerShell classification fixes in 0.8.15.

### Docs
- **Cross-project learning opt-in path corrected**: the opt-in marker is global, `~/.harness/global/.cross-project-enabled`, and patterns are stored in `~/.harness/global/patterns.jsonl`. The previously documented per-project marker never enabled sharing; create the global marker to opt in. (#272)

## [0.8.15] - 2026-11-17

Thanks to @Tomauskasz for the issue reports and reference PRs behind this release; fixes were reimplemented on main and credit each commit with Co-authored-by.

### Fixed
- **Project merge is lossless**: same-name files with different content are kept under a suffixed name, every per-project table and field moves in one transaction, promotion counters survive, and evolution records are deduplicated only when identical. `--delete-source` and dry-run refuse while any nested entry, differing evolved skill, or failed table copy remains. (#184, #185, #254, #255)
- **Legacy import**: observations keep their project, and completion is tracked per project, so the first migrated project no longer blocks the rest. (#257, #258)
- **Config overrides**: database environment overrides apply even when `config.toml` is missing or unreadable. (#251)
- **Memory recall scoping**: project and tag filters use exact membership instead of substring matches, the project filter runs inside the full-text query so a large project cannot hide another project's matches, stale nodes stay out of recall and graph neighbors, and MCP neighbors respect an explicit project. (#228, #229, #230, #266)
- **Memory data**: title dedup keeps a node for a new project, opening the database keeps explicit importance values, and malformed timestamps no longer crash recall. (#181, #232, #233)
- **Eval CLI**: `--help` prints usage, unknown flags or dimensions exit 2, a corrupted baseline is reported when regression runs, failed result or baseline writes exit 1, run files no longer overwrite each other, and eval no longer recurses into itself through make targets. (#195, #196, #197, #198, #350)
- **Failure classification**: PowerShell output, read-only cmdlets, timeout settings, and printed assert calls no longer produce false failures, and Windows backslash paths no longer form false debug loops. (#144, #189)
- **Reflection and evolution**: guard snapshots keep blocked versus warned rules, reflection stays inside the working project, accepts non-canonical Windows and vault paths, reads host UUID fallback files, and failed synthesis writes keep the work pending. (#165, #194, #203, #204, #206, #270)
- **Dashboard and native app**: a late Evolution response no longer overwrites another project's view, dismissed orbit pipelines stay dismissed, the native app registers its evolution commands and scopes orbit pipelines to the current project, and memory search results carry tags. (#211, #239, #240)
- **Orchestration**: the edit pause guard reads the state the orchestrator writes, a new start reopens a completed run with a fresh start time, and concurrent Windows starts no longer lose agents. (#187, #242, #243)
- **Windows**: linked worktrees resolve to the right project, polish runs `npx.cmd` formatters, the installer reports a locked binary instead of claiming success, Windows on Arm installs the x86_64 build, and `update --check` never runs an installer. (#164, #219, #224, #226)

### Security
- **Loopback-only Host**: the memory server and every dashboard request refuse any Host other than `localhost:{port}` or `127.0.0.1:{port}`, closing DNS rebinding access. (#234 follow-up)
- **Project selectors**: dashboard and native app project parameters must be plain slugs, so they cannot read or write outside the data directory. Project merge applies the same rule. (#220)
- **Session ids in file names** are sanitized in observe, polish, and resume, and the TypeScript error hint is masked before it reaches context.

### Changed
- `epic eval` exits 2 on unknown arguments and 1 when it cannot write its result.
- `merge-project --dry-run` exits 1 when the real run would refuse to delete the source.

## [0.8.14] - 2026-11-17

Thanks to @Tomauskasz for the issue reports and reference PRs behind most fixes in this release; the fixes were reimplemented on main and credit each commit with Co-authored-by.

### Fixed
- **Project merge keeps the source on failure**: `merge-project` now returns a failing exit code when any file fails to transfer, runs the global DB step in one transaction, and deletes the source project only after a full success with no unmerged entries left. Slug and canonical path checks stop it from merging a project into itself. (#183)
- **Eval no longer passes failing work**: `correctness` passes only when the test command exits 0 and the score reaches `min_pass_rate` (validated to 0..=1). `composite` treats a missing, invalid, or out-of-range score as FAIL instead of 1.0. (#178, #180)
- **Reward-hacking flag**: the metrics loader read `reward_hacking_suspected` as a number while it is stored as text, so it was always false. (#259)
- **Dashboard**: the web client no longer shows fabricated mock data when the API fails; orbit pipeline deletion accepts only `[A-Za-z0-9_-]+` ids and removes the exact `PIPELINE-<id>.json` (an empty id used to delete every pipeline file); non-object pipeline JSON no longer crashes `epic serve`; the native app loads sessions and pipelines for the current project only. (#210, #221, #222, #237)
- **Memory delete endpoints**: deleting a node removes its edges, and a missing node or edge returns 404 instead of crashing the handler. (#182)
- **Session start no longer touches project `.harness/`**: the pre-v0.1.4 legacy migration is removed. It could delete a committed `.harness/guard-rules.yaml` on the first resume. Legacy data now only produces a one-line hint with the target path. (#217)
- **Windows installer**: `install.ps1` downloads `epic-harness-<target>.zip`, the name releases actually publish. (#132)
- **Dashboard English labels**: 27 translation keys used by the Topbar,
  Dashboard, Memory, and Settings pages were missing from `en.ts`, so
  English (and the fallback for every other locale) rendered raw key names
  such as `selectProject`. `svelte-check` now reports 0 errors.
- **Agents page status flash**: the change detector read a nonexistent
  `state` field, so agent status changes never flashed. It now reads `status`.

### Security
- **Memory server rejects cross-site writes**: mutating requests with a foreign `Origin`, `Origin: null`, or `Sec-Fetch-Site: cross-site`, and non-JSON request bodies, are refused, and CORS allows only `localhost` and `127.0.0.1` on the bound port. A web page could previously post `text/plain` bodies into memory, which later reached the model through recall. (#234)
- **Secret redaction**: observations and polish snippets now redact secrets inside JSON keys, quoted and escaped values, auth headers, cookies, URL userinfo, common token formats, and PEM blocks, and they mask before truncating. (#177)
- Dashboard dev dependencies bumped to patched versions (vite 6.4.5,
  vitest 5.1.0, undici 7.30.1, source-map-js 1.2.2), clearing 13 Dependabot
  alerts. No shipped code changes: the dashboard ships as a prebuilt file.

### Changed
- Dependency bumps: tokio 1.54.1, tauri-plugin-shell 2.6.0, serial_test 4,
  libc 0.2.191, serde_json 1.0.154, svelte 5.57.3, svelte-check 4.7.8,
  @vitest/ui 5, @testing-library/jest-dom 7, vite-plugin-singlefile 2.3.4.
- CI runs the dashboard typecheck (`svelte-check`) and tests, and
  Dependabot now watches the `/app` npm dependencies.

## [0.8.13] — 2026-11-03

Per-version sections were not cut between 0.8.3 and 0.8.13; the entries
below cover that whole range.

### Added
- **Spec readiness gate**: `/spec` step 3 and the orbit auto-spec run one
  adversarial pass before approval and refuse approval while any `GAP:` line
  is open. Every gap and its resolution is recorded under `## Readiness Gate`
  in the spec file, with implementation notes added during `/go`.
- **`.epic/` team overrides**: `_dispatch` loads `.epic/team.md` (committed)
  and `.epic/team.local.md` (gitignored, wins) on top of the shipped skill
  defaults. Bullets under a `## <skill>` heading apply to that skill only, and
  `## spec` bullets are enforced as required spec content by the readiness
  gate. See `docs/project-overrides.md`.

### Fixed
- **polish no longer reformats Python projects that never adopted a
  formatter**: the PostToolUse polish hook ran `ruff format` (or `black`) on
  every edited `.py` file regardless of project config, turning a 1.8 KB fix
  into a 61 KB whole-file rewrite in the SWE-bench pilot. It now runs only the
  formatter the project opts into (`ruff.toml`, `.ruff.toml`,
  `[tool.ruff]`, or `[tool.black]` in `pyproject.toml`), matching the JS gate.
- **audit flags over-edits**: Step 1 adds `git diff --numstat` with an
  over-edit threshold, and audit:code adds a Diff minimality dimension that
  marks formatting-only hunks as WARN.
- **`--version` prints to stdout**: `epic-harness --version`, `-v` and the
  `version` subcommand wrote to stderr, so `$(epic-harness --version)` was
  empty. Now stdout, with an integration test pinning stdout/stderr/exit code.
- **Green test runs no longer recorded as failures**: the `test_fail`
  classifier's `test.*fail` pattern matched green cargo summaries
  ("test result: ok. 5 passed; 0 failed;"), poisoning every Rust project's
  observation data (success rates, pattern detection, skill attribution).
  Now matches non-zero failure counts only.
- **Guard blocks `git push -f origin main`** and every other force-push
  flag/ordering (`--force` after the ref, `--force-with-lease`, `-C` before
  `push`) — the old single-pattern rule only caught literal
  `--force <remote> main`. Also catches refspec force syntax
  (`git push origin +main`), short-flag bundles (`-qf`/`-fq`), and
  `--force-with-lease=<ref>`; chained commands (`a && b`) are split on shell
  separators so a plain `git push origin main` after `rm -f build.log` or
  `git checkout main` is no longer blocked by tokens borrowed from the other
  segment.
- **Orbit lock recovers after a crash**: a `running` pipeline file whose
  `updated_at` is older than 45 minutes (the SKILL.md crash-recovery
  threshold) is treated as stale, so a crashed orbit no longer blocks lock
  reclamation and every future `/orbit` with exit 1.
- **`test_fail` classifier both directions**: label-then-number summaries are
  now caught (Maven `Failures: 3, Errors: 0` previously recorded as
  `tool_success`), label-then-zero green summaries no longer match (dotnet
  `Passed! - Failed: 0`, mocha `0 failing`), and bare `assertion` in prose no
  longer classifies (only `AssertionError` / `assert.<fn>`).
- **Evolved skills re-inject on every compaction**: the resume dedup lock now
  applies only to plain `startup` — a second compaction in one session
  previously hit the same `resume.{sid}.compact.lock` and silently skipped
  injection. Missing `session_id` degrades to the date+pid fallback with a
  stderr warning instead of silently.
- **`update_meta_field` no longer wipes meta.json**: it read/wrote a partial
  `SkillSlowMeta` while every other writer used the full `SkillMeta`, erasing
  `name`/`active`/`synthesized` on every SessionEnd — silently reverting
  `evolve accept-synth`. meta.json now has a single schema (slow_updates
  lives on `SkillMeta`).
- **JSONL fallback records are backfilled**: reflect ingests today's JSONL
  fallback session files into SQLite (then removes them) — one later
  successful SQLite write used to strand fallback records forever.
- **Landscape history is project-scoped**: the bounded 100-row evolution
  read now uses the project filter — multi-project users got landscapes
  computed from other projects' records and lost their own pre-bound edits.
- **Frontier threshold scaling is opt-in**: `scaled_threshold` only applies
  when `class = "frontier"` is set explicitly. The default `auto` resolution
  depends on which env vars reach the short-lived hook process, so scaling
  on it silently halved pattern sensitivity and made the same session evolve
  different skills on different machines.
- **Seesaw synthetic exclusion via flag**: the digester sets
  `TaskDigest::synthetic` at label creation (single source of truth);
  consumers read the flag instead of re-deriving it from the string, and
  registries written before the flag are scrubbed of legacy
  "session"/"segment-N" entries on load.
- **Skill counts consistent everywhere**: 25 skills (9 pipeline + 16
  quality) across AGENTS.md, README (all locales), and docs — the headline
  claimed 8+17 and locale tables still said 26/27.
- `epic-harness` hook subcommands share one `HOOK_SUBCMDS` list for the
  stdin decision, so a newly added hook can no longer silently miss stdin
  and fall back to `HookInput::default()`.
- **reflect JSONL fallback actually engages** when the SQLite read fails —
  it previously returned early and silently dropped the whole evolution round.
- **Polish feedback reaches reflect**: polish results are written to SQLite
  (primary) with JSONL fallback, matching observe — the JSONL-only path was
  never read by reflect, so the documented Polish→Observe feedback loop was
  dead.
- **Seesaw gate no longer self-blocks**: digests from non-orbit sessions
  ("session"/"segment-N" ids, reused across days) are skipped — the max-only
  registry converged to 1.0 and then blocked all seeding forever.
- **Evolved skills re-inject after compaction**: the resume lock is keyed by
  `session_id + SessionStart source`, so `compact`/`clear` re-inject while
  plain `startup` still runs once per session.
- **`epic orbit lock|unlock`** — concurrent-orbit guard actually exists now
  (the previous comment claimed one that didn't). `skills/orbit` Step 0
  acquires it; stale locks are reclaimable once no pipeline is `running`.
- **Headless-safe CLI**: only hook subcommands read stdin — `epic orbit
  lock`, `epic slug` etc. no longer hang when stdin is an open pipe.
- `registry/scripts/install.js` no longer calls the removed `install`
  subcommand; seeding happens idempotently in `epic resume`.

### Changed
- **Model-class awareness**: new `[model]` config section (`class: auto|frontier|light`,
  auto-detected from `ANTHROPIC_MODEL`/`CLAUDE_MODEL`/…). Frontier-class runs scale
  pattern thresholds (`frontier_threshold_scale`, default ×2 — a frontier failure
  streak is a stronger signal), skip template skill-body injection, and tune the
  injection budget (`inject_per_skill_chars` / `inject_total_chars`).
- **Synthesis-only injection for frontier models**: seeded skills carry a
  `synthesized` flag (set by `evolve accept-synth`); template bodies are withheld
  from SessionStart injection on frontier-class models and announced as
  "awaiting accept-synth". `resume` also prints the pending-synthesis backlog
  count to stdout (stderr hints never reached the model — the loop only closed
  if a host ran `/evolve` on its own).
- **vuln-scan rewritten reasoning-first**: trust-boundary mapping → data-flow
  tracing → sink-context encoding judgment; grep demoted to a candidate
  accelerator (never a finding source); framework-specific raw-escape sinks
  (Knex/Prisma/SQLAlchemy/Sequelize/Django/Rails) added; findings must cite
  source→sink chain; clean scans must name traced entry points.
- **SWE-bench main run unblocked**: `benchmarks/ab/build_manifest.py` samples the
  preregistered difficulty bands into the `manifest.jsonl` `run_swebench.sh`
  consumes (deterministic per seed). Note: the current map holds only 3 B4
  instances, so a 5/band pilot needs `--bands B1,B2,B3`.
- Skill counts unified at 25 across README, AGENTS.md, plugin.json, and all
  9 i18n locales (was a 26/27/19 mix); i18n locales synced with the removed
  features (prompt auto-tuning, instincts) and new wording.
- **polish tsc runs incremental + debounced** (5 s, per-workspace tsbuildinfo
  in the temp dir) and resolves the workspace-local `tsc` binary directly —
  no more blocking full `npx tsc` on every TS edit.
- **Attribution verdicts are reported, not enforced**: a skill trailing its
  holdout arm is flagged in dashboards, never auto-deleted (3-vs-2 samples
  carry less evidence than session-difficulty variance).
- `gateguard_hints` default off — frontier models run their own verification
  loops; static post-edit hints were noise.
- `skills/_dispatch` trimmed: clear-signal-only triggering, dead routing rows
  and the unwritten psychographic section removed; `skills/context` defers
  compaction timing to the host; `skills/simplify` trigger raised to
  500 lines.
- reflect bounds its landscape history read to the last 100 records.
- Stale `resume.*.lock` files pruned (7 days) on session start.

### Removed
- Dead evolution code (~1,300 lines): `auto_tune_skills` and prompt-tuning
  infrastructure, the instincts extract/promote pipeline (promotion required
  ≥2 projects but extraction always produced one), unwired
  `ModifySkill`/`AddGuardRule`/`AddInstinct`/`ModifyConfig` edit types and
  their guard-rule editor, the `processor` hook wrapper, and the
  `[instinct]` config section (existing keys are ignored, not an error).

## [0.8.2] — 2026-07-09

### Changed
- **Skill synthesis is now host-agnostic**: `reflect` no longer spawns a
  synchronous `claude -p --model haiku` subprocess (which could hang or time
  out under slow/remote hosts). It now emits a pending-synthesis manifest
  (`$HARNESS_DIR/pending_synth.jsonl`) with masked failure evidence + the
  template body; any host agent synthesizes a better body out-of-band and
  submits it via the new `epic-harness evolve accept-synth --skill <name>
  [--file <path> | --stdin]` CLI, which re-validates and re-runs the Critic
  gate before applying it. Unconsumed manifests leave the template body in
  place — synthesis can only improve a skill, never block seeding.

### Removed
- `[evolution]` config fields `llm_synthesis_cmd`, `llm_synthesis_model`, and
  `llm_synthesis_timeout_secs` — no longer meaningful now that synthesis runs
  out-of-process via the manifest protocol above. Existing values for these
  keys in `config.toml` are silently ignored (no error). `llm_synthesis` and
  `llm_synthesis_max_per_session` are unchanged and still apply.

### Fixed
- **`reflect` SQLite `near "DO"` error**: the legacy `metrics_state` /
  `skill_attribution` primary-key rebuild (`(key)` → `(key, project)`) used a
  compound `INSERT...SELECT...ON CONFLICT DO UPDATE` that sqlx's `Any` driver
  rejected as a syntax error, leaving affected databases stuck on the old
  single-column PK and breaking every subsequent `ON CONFLICT (key, project)`
  write. Rebuilds now use `INSERT OR REPLACE INTO ... SELECT` instead (no
  `ON CONFLICT` needed for a copy into an empty table). Also fixed a
  Postgres-style `$1,$2,$3` placeholder bug in the legacy JSONL→SQLite
  `import_metrics` migration path.

## [0.8.1] — 2026-07-03

Ring 3 rework: the evolution loop now closes in code, measures honestly, and
uses the LLM for the one step that needs intelligence.

### Added
- **LLM skill synthesis** (`src/evolve/synthesis.rs`): seeded skill bodies are
  synthesized by a headless `claude -p` call from the session's real failure
  evidence (per-category error snippets, counts, detected patterns) instead of
  static templates. Falls back to the template body on any failure; synthesized
  content passes the same validate → Critic → gate path. Config:
  `[evolution] llm_synthesis` / `llm_synthesis_cmd` / `llm_synthesis_model` /
  `llm_synthesis_timeout_secs` / `llm_synthesis_max_per_session`. Recursion
  guard via `EPIC_SYNTH_CHILD=1` + `EPIC_HOOK_PROFILE=minimal`; disabled in
  debug builds unless `EPIC_SYNTH_FORCE=1`.
- **Error snippet evidence**: `SessionAnalysis.error_snippets` — one masked,
  truncated representative snippet per failure category.
- **Holdout A/B attribution**: deterministic date-keyed rotation
  (`hash(skill, date) % attribution_holdout_modulus`) withholds under-evaluation
  skills for ~1/3 of days; `avg_score_without` now averages genuine holdout
  sessions (`SkillAttribution.sessions_holdout`, new SQLite column with
  idempotent migration). Config: `attribution_eval_sessions`,
  `attribution_holdout_modulus`.
- **Deterministic evolved-skill injection**: `epic resume` prints active
  evolved skills' bodies to stdout so SessionStart injects them into context —
  no more reliance on `_dispatch` prompt obedience to scan `evolved/`.

### Changed
- Skill eviction now requires evidence from both arms (≥3 active AND ≥2
  holdout sessions) instead of acting on the confounded legacy delta.
- Attribution scores only skills the session actually saw: the pre-seed skill
  listing is used, so skills seeded at session end no longer get credited with
  that session's score.
- `_dispatch` no longer instructs the model to scan `$HARNESS_DIR/evolved/`
  (holdout-arm skills must stay out of context).

### Fixed
- Cargo.toml description and AGENTS.md structure line now match the real skill
  count (26 + `_dispatch`).
- Holdout partition now uses the session-start date on both `resume` and
  `reflect`, so a session spanning UTC midnight no longer credits an
  active-injected skill to the holdout baseline (the confound this rework
  removed).
- `mask_secrets` now masks absolute file paths (Unix/Windows/tilde-home) so
  error snippets can't leak repo paths into the synthesis prompt or generated
  skills.
- LLM synthesis default timeout/per-session tightened (30s×2 → 10s×1) to keep
  the reflect SessionEnd hook well under host hook budgets.

## [0.8.0] — 2026-06-26

The plugin-native release. epic-harness now distributes as a single plugin layout that Claude Code, agy (Antigravity CLI), and codex read directly from disk — the `install` subcommand and the embed+copy pipeline are gone.

### Changed — Plugin-native distribution (breaking)
- **Removed `epic-harness install`/`uninstall`** + `install.rs`/`install_wizard.rs` (~2,330 LOC). Skills, hooks, and the `harness-mem` MCP server now load from a root plugin layout (`plugin.json`, `skills/`, `hooks.json`, `.mcp.json`) read directly by each tool.
- **Skills moved to repo root** (`registry/skills/` → `skills/`). `registry/commands/` dropped (commands were already consolidated into skills).
- **Config seeding relocated**: `~/.harness/config.toml` + `HARNESS.md` are now self-seeded by the resume hook (`config::ensure_global_config`) on first session — idempotent (config.toml write-once, HARNESS.md synced only when stale).
- **Tool support narrowed to Claude Code + agy + codex.** The cursor/opencode/cline/aider integrations were removed.

### Added
- **agy (Antigravity CLI) support**: root `plugin.json` manifest + auto-scanned `skills/`/`hooks.json`/`.mcp.json`. `agy plugin validate .` passes (27 skills + hooks processed).
- **Telemetry documentation**: dedicated `## Telemetry` section in README + 9 i18n + quickstart — what is collected (command/duration/outcome/failure class/hook events + product/version/os/install_id), what is never collected (code/paths/secrets/PII), opt-out default-on, `epic-harness telemetry status|on|off`.
- Unit tests for `ensure_global_config` (config.toml write-once, HARNESS.md stale-only sync).

### Fixed
- Security: `time` 0.3.45 → 0.3.47, `undici` 7.25.0 → 7.28.0 (7 of 8 dependabot advisories). `glib` 0.20 remains blocked on tauri's `gtk-rs ^0.18` pin — upstream, tracked separately.
- The `check` phase is unified into `audit` everywhere (manifests, orbit, go/ship/_dispatch skills, integrations, docs).

## [0.7.0] — 2026-06-19

The HarnessX evolution-engine release. Adapts the AEGIS pipeline (arXiv:2606.14249v1) to epic-harness's single-agent, per-project evolution loop. The evolution engine went from "reactive single-agent + SKILL.md-only" to **strategic, typed, regression-protected, and self-verifying**. ~5,000 LOC across 5 PRs (#75–#80), +69 tests, all CI green. Driven by the gap-analysis at `docs/analysis/harnessx-vs-epic-harness-gap-analysis.md` (vault mirror `ref-010`).

### Added — Evolution engine
- **Digester** (`src/evolve/digester.rs`): compresses a session's observations into per-task `TaskDigest`s — binary outcome, ranked failure categories, implicated components, evidence excerpts, tool trajectory, cross-iteration persistence. Paper §4.3.
- **Planner** (`src/evolve/planner.rs`): builds an `AdaptationLandscape` (persistent failures, attempted edits, edit-type coverage, untried edit types, component heatmap) and flags under-exploration. Paper §4.3 — the primary defense against local-minimum bias.
- **Typed edits** (`src/evolve/edits.rs`): `HarnessEdit` enum (AddSkill/ModifySkill/AddGuardRule concrete; ModifyConfig/AddInstinct reserved) with a falsifiable `EditManifest` per edit (edit_type/target/intended_effect/predicted_impact). Paper §4.3 / Table 9. `edit_type` now persists in SQLite and round-trips (was hardcoded `AddSkill`).
- **Seesaw** (`src/evolve/seesaw.rs`): per-task regression gate that blocks seeding when a previously-solved task regresses beyond tolerance. Paper §4.1. (Deliberately per-task, not per-dimension — the paper §6.6 proves per-dimension gating misses sub-threshold coupling.)
- **Variant isolation** (`src/evolve/variants.rs`): `VariantPool` with fork-on-regression (spawns a sibling variant rather than overwriting) and warm/cold stack-based routing. `MAX_VARIANTS` separate from `MAX_EVOLVED_SKILLS`. Atomic persistence. Paper §4.5 — the real catastrophic-forgetting defense.
- **Reward-hacking detection** (`src/evolve/metrics.rs::detect_reward_hacking`): least-squares slope of output_quality vs execution_cost (efficiency proxy, higher=better) over a configurable window. Configurable thresholds in `EvolutionConfig`. Now computed + persisted (was a dead flag).
- **Critic layer** (`src/evolve/critic.rs` + `registry/skills/_critic/SKILL.md`): deterministic in-loop Critic (no external LLM, per project rule) that suppresses seeding under reward hacking and rejects manifests claiming score lifts that contradict evidence. The `_critic` skill is the out-of-band LLM counterpart for non-local effects.
- **Falsifiability ledger**: each shipped edit's `EditManifest` is persisted to `EvolutionRecord.manifests` + a `manifests.jsonl` sidecar. (The cross-round Critic read that verifies predictions held is honestly documented as a deferred follow-up — the write loop is wired.)
- **AddGuardRule concrete editor** (`src/hooks/guard.rs::append_guard_rule`): appends a blocked/warned rule to the project's `guard-rules.yaml` via atomic read-modify-write, round-trip safe through the incumbent parser. Makes the Planner's `add_guard_rule` untried-edit-type attemptable.
- **Regression harness** (`tests/evolve_regression_test.rs`): 6 hermetic scenarios (no live benchmark, no SQLite, no network, no HOME redirect) locking the seesaw/variant/planner/outcome-score contracts — the validation substrate the gap-analysis demanded before the engine's claims could be trusted.
- **Processor abstraction** (`src/hooks/processor.rs`): `HookPoint` enum (6 lifecycle points ↔ subcommands) + `Processor` trait + static dispatch table wrapping the existing `run()` hooks unchanged. Representational seam (paper §3.2) — a full in-process pipeline redesign was explicitly rejected as the most invasive change.

### Added — Harness as a first-class object
- **`HarnessSnapshot` + CLI** (`src/evolve/snapshot.rs`, `src/harness_cli.rs`): `epic harness snapshot` (JSON + deterministic content hash), `epic harness diff <a> <b>`. `restore` deferred (destructive). Was dead code; now constructed.

### Added — Dashboard surfacing (PR #80)
- **5 new dashboard handlers** (`src/serve.rs`): `get_seesaw_registry`, `get_variant_pool`, `get_harness_snapshot`, `get_adaptation_landscape`, `get_manifests` (tail-reads the falsifiability ledger, capped 50).
- **3 previously-broken dashboard panels fixed**: `get_session_snapshots`, `get_global_patterns`, `get_effect_pending` were returning `"null"` via the dispatch fallthrough; now implemented.
- **Evolution.svelte**: reward-hacking warning banner (when `reward_hacking_suspected`), Seesaw/Variants/Adaptation-landscape panels, `edit_type` column in evolution history. `Promise.allSettled` so a cold project degrades gracefully.
- `harness.ts`: client wrappers + types (`SolvedTaskRegistry`, `VariantPool`, `HarnessSnapshotData`, `AdaptationLandscape`, `EditManifestEntry`); `HarnessMetrics` gains `reward_hacking_suspected` + `epoch_class`.

### Added — Documentation
- `docs/references/operational-mirror.md`: maps the evolution engine onto RL vocabulary (state/action/reward + the three pathologies → concrete defenses) with a tuning guide. Paper §4.1–4.2, §7.3.
- `dimension:` frontmatter on 6 core static skills (tdd/secure=control_and_safety, verify/perf=evaluation_and_reward, debug=observability, simplify=context_assembly).

### Fixed
- **Seesaw `reg.update()` latent bug**: the solved-task registry update now only runs when the gate passed. Previously it ran unconditionally, which could raise a task's best-of on a regressing round's coincidental high scores and mask future genuine regressions.
- **Flaky `rebuild_produces_stable_hash` test**: switched from live `build_snapshot()` (which diverged when a parallel test wrote to `evolved_dir()`) to a hermetic fixture.
- **SQLite DDL migration**: `evolution_records.edit_type` added via idempotent `ensure_column` (pragma_table_info guard + `AssertSqlSafe`), so existing databases upgrade without manual surgery.
- **Reward-hacking + epoch_class SQLite round-trip**: were hardcoded `false`/`None` on load; now read from the `metrics_state` key/value table.

### Changed
- `seed_smart_skills()` split into `plan_skill_edits()` (pure planner, emits `Vec<HarnessEdit>`) + `apply_skill_edits()` (Critic-verifies then applies) — signature preserved, behavior unchanged for the common path.
- `EditManifest`, `Metrics` now derive `Serialize/Deserialize/Default`.
- `cargo clippy --all-targets -- -D warnings` remains clean across the stack; 643 lib + 6 regression + 7 CLI tests.

### Known limitations (documented in code)
- Falsifiability loop is write-only: manifests persist, but the cross-round Critic read is a deferred follow-up.
- Seesaw is deliberately coarse (per-task); sub-threshold coupling out of scope — variant isolation is the practical mitigation.
- `AddGuardRule` editor is concrete but Planner auto-emission is not wired (conservative).
- `HarnessSnapshot restore` deferred (destructive).
- Processor trait is a representational wrapper (main.rs dispatch unchanged).

### Added — Project-scoped dashboard (#92, #93)
- File-based evolution readers (`seesaw`/`variants`/`snapshot`/`manifests`) thread `project` via `*_for(project)` — every dashboard panel now reflects the selected project.
- `metrics_state` / `evolution_records` / `score_history` / `skill_attribution` writers bind the project slug; `metrics_state` and `skill_attribution` gained composite PKs `(key, project)` / `(skill_name, project)` via idempotent table-rebuild migrations.
- `score_history` DELETE is project-scoped (was whole-table — a latent cross-project data-loss bug).

### Fixed — Evolution engine accuracy (#95)
- `EditType::from_db_str` no longer distorts unknown DB values into `AddSkill` — added `EditType::Unknown` (excluded from coverage) and made `"add_skill"` explicit.
- `edit_type_roundtrips` test timestamp is index-based; `token_estimate` / `estimate_tokens` documented as intentional scaffold.

## [0.6.5] — 2026-06-15

### Fixed
- **Dashboard always shows the installed version**: the sidebar had a hardcoded `v0.4.1` and `__APP_VERSION__` was declared but never defined, so the dashboard version display was frozen regardless of the installed release. The running binary now stamps its own `CARGO_PKG_VERSION` into the served HTML via `<meta name="harness-version">` (`serve.rs`), and the sidebar reads it at runtime (build-time `__APP_VERSION__` from `app/package.json` is the `vite dev` fallback). The version is now correct for every install/update without depending on a frontend rebuild. `app/package.json` was added to the version-bump checklist.
- **Release build reproducibility**: `Cargo.lock` is now tracked (it was gitignored). The v0.6.4 release failed in CI because, without a lockfile, CI resolved `brotli-decompressor` 5.0.2 (published 2026-06-13), which broke `brotli` 8.0.3's `implement_allocator` macro. The committed lock pins `brotli-decompressor` to 5.0.1, matching the successful v0.6.3 build. Otherwise identical to 0.6.4.

## [0.6.4] — 2026-06-15

### Fixed
- **Observations lost project attribution**: `insert_observation_pool` dropped the `project` column, so ~30% of observations written since the per-project → global db consolidation had blank project. The project slug is now bound at the observe hook call site and threaded through the store layer.
- **`migrate` targeted the wrong database**: `open_migrate_conn` opened the per-project db instead of the global one, so `migrate` and `migrate --to-global` wrote to the wrong database. Now targets global `~/.harness/harness.db`. Removed the dead per-project `harness_db_path()`.
- **Sessions merge schema drift**: `merge_attached_db_async` referenced stale session columns (`snapshot_json`/`millis`); aligned with the current `pending_tasks`/`context_usage`/`created_at_millis` columns.
- **DDL divergence from production**: `DDL_SQLITE` was missing the `project` column on 7 tables (`sessions`, `evolution_records`, `metrics_state`, `score_history`, `orch_runs`, `orch_control`, `promotion_counters`); aligned so fresh dbs match the production global db schema.

## [0.6.3] — 2026-06-12

### Added
- **`epic slug` CLI subcommand**: prints the worktree-safe project slug; used in Cursor hooks.

### Fixed
- **Project slug in linked worktrees**: `project_slug()` now uses `git-common-dir` to resolve a stable slug in linked worktrees instead of CWD dirname.
- **Orchestration test flakiness**: added the `serial` attribute to env-mutating tests to prevent race conditions.
- **Episteme ingest**: disabled Episteme integration in reflect session metrics and removed the broken dependency.
- **src-tauri build**: prefixed unused project params to satisfy the compiler after signature changes.

### Changed
- sqlx requirement updated from 0.8 to 0.9.

## [0.6.2] — 2026-06-10

### Fixed
- **FTS5 search broken after rusqlite→sqlx migration**: `search` and `recall` commands returned empty results because FTS virtual table columns were inaccessible via `sqlx::AnyPool`
  - Two-step rowid query pattern: `SELECT rowid FROM nodes_fts WHERE MATCH ?` → `SELECT ... FROM nodes WHERE rowid IN (...)`
  - Schema DDL now includes `CREATE TRIGGER IF NOT EXISTS` for `nodes_ai/au/ad` to keep FTS index in sync automatically
  - `migrate_fts_schema()`: auto-detects old 3-column FTS tables and migrates to 6-column (id, title, body, tags, projects) with content=nodes
  - Removed manual `DELETE/INSERT INTO nodes_fts` from upsert/delete — triggers handle sync
- **src-tauri dashboard build broken after sqlx migration**: function signatures changed during migration but `src-tauri` (separate crate) wasn't updated
  - Added pool-only alias functions: `load_metrics_all_pool`, `list_recent_snapshots_all_pool`, `query_recent_records_all_pool`, `query_obs_stats_all_pool`, `list_all_pipelines_pool_limited`
  - Fixed call sites in `src-tauri/src/commands/harness.rs` to use new signatures
- **Duplicate exports in dashboard harness.ts**: removed duplicate `getOrchestratorRun` and `getOrchestratorAgentStatus` function blocks
- **`store::pool` visibility**: changed `pub(crate)` → `pub` for cross-crate access from `src-tauri`

## [0.6.1] — 2026-06-10

### Fixed
- **`cargo fmt` failure**: reformatted `detect_stack()` C# detection block and Java/Kotlin `pom.xml`/`build.gradle` condition in `src/eval/config.rs` to satisfy rustfmt

## [0.6.0] — 2026-06-09

### Added
- **Security pipeline (Ring 2)**: three new skills ported from [defending-code](https://github.com/anthropics/defending-code-reference-harness)
  - **threat-model**: trust boundary analysis, threat actor enumeration, threat scenario generation → `THREAT_MODEL.md`
  - **vuln-scan**: 4-dimension systematic scanner (injection, auth, data exposure, dependencies) → `VULN-FINDINGS.json`
  - **triage**: adversarial validation with severity adjustment, chaining analysis, root-cause grouping → `TRIAGE.json`
  - Pipeline flow: `/threat-model` → `/vuln-scan` → `/triage`
- **Prompt auto-tuning for evolved skills**: underperforming skills receive targeted tuning guidance based on A/B score gaps
  - Tuning sections appended after `<!-- auto-tuned -->` delimiter — original content never modified
  - Auto-rollback after 3 consecutive declining sessions (`TUNING_DECLINE_LIMIT`)
  - History tracked in `SkillMeta.prompt_tuning_history` (capped at 10 entries)
  - New functions: `auto_tune_skills()`, `append_tuning_section()`, `strip_tuning_sections()`, `build_tuning_section()`
  - 10 new unit tests covering serialization, scoring, decline counting
- **Audit `--strict` mode**: trust boundary isolation for reviewer/auditor independence
  - Artifact-only delivery: audit modes receive only diff + spec, no builder context
  - Cross-check independence: code/security/test modes run blind until synthesis
  - Blind scoring: prevents anchoring bias between modes
  - No self-review: builder session excluded from audit agent selection
  - Activation: `--strict` flag or `mode: strict` in `.harness/engagement.md`
- **Engagement context**: optional `.harness/engagement.md` for security assessment scoping
  - Defines: Authorization, Scope (in/out), Constraints, Environment, Exclusions
  - `secure` skill checks for engagement context and loads scope if present
  - Reference template: `docs/references/engagement.md`
- **Tiered verification ladder** in `/ship`: T0 (build) → T1 (tests+lint+fmt) → T2 (AC verification) → T3 (security)
  - T1/T2 auto-retry ≤3 times
  - T3 conditional on engagement.md or security-scope diff
- **Semantic deduplication** in `/audit`: cross-mode finding dedup between parallel checks and synthesis
  - NEW/DUP_BETTER/DUP_SKIP classification
  - Severity reassessment across modes (highest severity wins)
- **SkillOpt-inspired evolution optimization**: three deep learning-inspired techniques adapted from [SkillOpt](https://arxiv.org/abs/2605.23904) for natural language skill evolution
  - **Negative Feedback Buffer**: persists rejected skill proposals with TTL-based expiry to prevent re-generating known-bad skills
  - **Minibatch Reflection**: decomposes observations into fixed-size batches for structural pattern extraction, catching micro-patterns hidden by session averages
  - **Slow/Meta Update**: epoch classification (Improving/Regressing/PersistentFailure/StableSuccess) with slow parameter tracking per evolved skill
- Ineffective skill auto-eviction: skills that demonstrably lower session scores are automatically removed after 3+ sessions of negative attribution
- New config options: `rejected_buffer_ttl` (default: 10) and `minibatch_size` (default: 8) in `[evolution]` section
- New types: `RejectedEntry`, `MinibatchInsight`, `EpochClass` in `src/shared/evolution.rs`
- New functions: `analyze_minibatches()`, `classify_epoch()`, `update_meta_field()`, rejected buffer CRUD
- **Eval skill + CLI**: project quality & regression evaluation with 4 dimensions (correctness, performance, quality, regression)
  - `epic eval --init` scaffolds eval.yaml with auto-detected stack (Rust/Node/Python/Go/Java)
  - `epic eval --json` outputs structured results for CI pipelines
  - `epic eval --baseline-update` saves current run as baseline for regression comparison
  - LLM-as-judge integration in SKILL.md for quality dimension (deferred to LLM session)
  - Orbit integration: Step 5.5 Eval phase inserted automatically when eval.yaml exists
  - New modules: `src/eval/{mod,config,runner,baseline,report}.rs`

- **`eval` benchmark auto-detect and in-repo baselines** (#73)
  - `Benchmark` struct gains `command` and `result_type` fields; benchmarks are now executed
  - `eval --init` scans for `benchmarks/eval_runner.py`, `Makefile eval`, `justfile eval` and pre-populates `benchmarks:` list
  - Baselines default to in-repo `benchmarks/baselines/latest.json`; results save to `benchmarks/results/`
  - `result_type: composite` parses `composite`/`score` float from JSON stdout (e.g. Episteme eval_runner.py output)
  - Warns at runtime when benchmark infrastructure exists but `benchmarks:` is empty
  - `correctness` and `quality` dimensions no longer inject stack-based defaults (`cargo test`, `cargo clippy`) — eval delegates build/test/lint to `verify`

- **`merge-project` subcommand**: consolidate duplicate project slugs into one
  - Three-layer merge: global `harness.db` (UPDATE project column), per-project `harness.db` (ATTACH + INSERT OR IGNORE), file-based data (`obs/`, `sessions/`, `evolved/`, `evolution.jsonl`, `orbit/`)
  - `--dry-run` previews row/file counts without writing
  - `--delete-source` removes the source directory after a successful merge
  - Handles composite-PK tables (`metrics_state`, `skill_attribution`, `promotion_counters`) with conflict-aware merge strategies

### Changed
- **Skill descriptions normalized**: removed `Trigger:` prefix from all 14 skill descriptions, applied consistent `[What it does]. [When to use]` pattern
- Skill count: 23 → 26 (9 pipeline + 17 quality gates)

## [0.5.0]

### Added
- **SQLite operational store**: all project operational data (observations, sessions, metrics, evolution, orbit pipelines, evolved skills) now stored in `harness.db` alongside the existing `memory.db` knowledge graph
- `epic-harness migrate` subcommand: import legacy JSONL/JSON data into SQLite (`--dry-run` to preview, `--reset` to retry interrupted migration)
- `store::observations::query_latest_observations_conn()`: query N most recent observation records

### Changed
- Dashboard commands (`get_harness_metrics`, `get_orbit_pipelines`, `get_evolved_skills`, `get_obs_summary`) now read from SQLite instead of file I/O
- `observe` hook writes to SQLite first, falls back to JSONL on write failure
- `reflect` hook reads/writes metrics and evolution data from SQLite
- `snapshot` hook syncs sessions and orbit pipelines to SQLite
- Web dashboard HTML response now includes `Cache-Control: no-cache` header to prevent stale UI

### Migration Guide

Existing users with JSONL/JSON data should run once after upgrading:

```bash
epic-harness migrate --dry-run   # preview what would be imported
epic-harness migrate             # perform the import
```

Original files are **not deleted** after import. New users are automatically on SQLite — no action needed.

## [0.4.9] — 2026-05-29

### Added
- Dashboard: auto-build Tauri app in CI, agent dismiss action, orbit pipeline dismiss
- README: static badge links fixed

## [0.4.8] — 2026-05-28

### Added
- Dashboard: orbit full-auto mode, pipeline dismiss, agents done-separation, Ring 1 skill rename

## [0.4.7] — 2026-05-27

### Fixed
- Dashboard: dynamic version injection, evolution history newest-first sort, council auto-proceed, security hardening

## [0.4.6] — 2026-05-26

### Added
- Install: brew + cargo-binstall cascade fallback when binary not found

### Changed
- Rename `check` skill to `audit` for consistency with pipeline naming
- Remove Antigravity integration section from docs

## [0.4.5] — 2026-05-26

### Added
- Antigravity (Gemini CLI) plugin package with install docs and i18n translations
- Cursor integration: sessionStart + preCompact hooks, `.cursor/skills/` generation
- Plugin manifests: declare hooks and mcpServers in Claude/Codex plugin.json

### Changed
- Cursor: migrate commands to skills format
- Antigravity: switch from install.rs to plugin-only distribution
- i18n: sync installer URLs, remove stale Codex install command
- README: rewrite top description for multi-tool positioning
- Remove deprecated Codex and Antigravity file-based plugin files

### Fixed
- Dashboard: i18n double-call in Agents page

## [0.4.4] — 2026-05-25

### Changed
- Unified all commands into skills, removing the separate command layer

## [0.4.3] — 2026-05-25

### Fixed
- Hooks: use event-specific stdout for codex/antigravity protocol compatibility

### Changed
- README updated for v0.4.2 release
- Codex removed from install wizard

## [0.4.2] — 2026-05-24

### Added
- Antigravity (Gemini CLI fork) integration: extension manifest, hooks, skills, commands
- `_dispatch` skill: core router that auto-invokes matching skills on context signals
- `agent-introspection` skill: failure recovery on 3+ consecutive errors
- `reflect` skill: 5-dimension evidence-based self-assessment
- `orchestrate` skill: multi-agent orchestration status and control
- `discover` skill: problem discovery via 5 Whys, JTBD, Socratic method
- `context` skill: session restoration from snapshots

### Changed
- Consolidated `commands/`, `skills/`, `agents/` into unified `registry/` structure (#26)
- Replaced gemini-cli integration with antigravity plugin
- Fixed 16 accuracy issues across skills, commands, presets, and integrations
- Optimized 12 skill/command description fields (~236 tokens saved)
- Fixed `_dispatch` and `reflect` referencing non-existent `mem_query` → `mem_list`
- Fixed `orchestrate` inbox path accuracy
- Fixed `orbit` evolve trigger logic for CI failures
- Fixed `evolve` cross-project path and `resume.ts` → `resume.rs`
- All preset skills now include required `## Red Flags` section
- Added 4 structural sections (Process, Anti-Rationalization, Evidence Required, Red Flags) to `_dispatch`

### Fixed
- Orchestrate test race condition with `serial_test::serial`
- ARM64 Linux CI build failure: lowered `rust-version` to 1.87.0
- ARM64 CI runner updated to `ubuntu-24.04-arm` via cargo-dist custom runners

## [0.3.3] — 2026-05-09

### Added
- Agent judgment known issues section in all READMEs
- Version bump checklist in AGENTS.md (Cargo.toml, package.json, plugin.json, git tag)

### Changed
- Reorganized project structure: `commands/`, `skills/`, `agents/`, `presets/` → `registry/`; docs → `docs/`
- Renamed syntagma references to episteme across docs and build
- `/orbit` isolates pipeline in git worktree to prevent session conflicts
- AGENTS.md synced with latest project content (replaced outdated template)
- CLAUDE.md consolidated to reference AGENTS.md
- Marketplace.json descriptions updated (6 → 8 commands)
- 9 i18n READMEs added (de, es, fr, hi, ja, ko, pt-BR, zh-CN, zh-TW)

## [0.2.1] — 2026-04-25 [YANKED]

> **YANKED**: This release wrote Claude hook commands containing `${CLAUDE_PLUGIN_ROOT}` into global `~/.claude/settings.json`.  
> That variable is only available in plugin-scoped hooks, causing runtime hook errors in global settings.

### Fixed
- **`epic install claude` now installs hooks**: Claude integration now syncs hook definitions into `~/.claude/settings.json` (from embedded `hooks/hooks.json`) instead of reporting zero installable files, so PreToolUse/PostToolUse/Session hooks are actually applied after install.

### Changed
- Install help/list output now includes `claude` in both install and uninstall integration lists.
- Added regression tests for Claude install behavior:
  - `settings.json` hook merge semantics are validated.
  - Claude canonical file generation remains explicitly empty (`generate_canonical_files("claude")`).

## [0.2.0] — 2026-04-19

### Added
- **Unified Memory system** (`harness mem`): cross-agent knowledge graph stored in `~/.harness/memory.db` (SQLite + FTS5), shared by all supported coding agents
  - 15 CLI subcommands: `add`, `edit`, `delete`, `query`, `search`, `related`, `link`, `graph`, `export`, `serve`, `validate`, `migrate`, `context`, `mcp`, `mcp-install`
  - **SQLite + FTS5 storage**: single `~/.harness/memory.db` — fast full-text search, ACID transactions, WAL concurrency; no rg/grep subprocess
  - **Auto-migration**: legacy `nodes/*.md` + `edges.jsonl` automatically imported into SQLite on first run
  - **`mem export`**: dumps all nodes to `~/.harness/exports/<id>.md` for Git-diffable plain-text backup; supports `--out <dir>` and `--dry-run`
  - Knowledge graph: typed nodes (concept/pattern/project/decision/error) + directed edges (uses/extends/conflicts/replaces/related/caused_by)
  - Web UI: `harness mem serve` → `http://localhost:7700` — D3.js force-directed graph, realtime search, CRUD, EN/KO language toggle, dark theme
  - **MCP server** (`epic-harness mem mcp`): native Rust stdio JSON-RPC 2.0 server, 5 tools — no Node.js required; register via `harness mem mcp-install [--force]`
  - Auto-recording: PostToolUse hook detects decisions/patterns → auto-stores (fire-and-forget, secret-masked)
  - Session context injection: relevant project memories injected at session start via `resume` hook
  - Migration: `harness mem migrate --all [--dry-run]` converts existing per-project memories to unified store
  - Security: 127.0.0.1 binding, UUID v4 strict path validation, secret masking, sensitive file path filtering
  - > ⚠️ **This feature is still in development.** Some capabilities described above may not yet be functional.
- **opencode integration**: JS plugin (`plugins/epic-harness.js`) for session/tool lifecycle hooks, 6 commands, 4 agents → `~/.config/opencode/`
- **cline integration**: 5 executable hook scripts (PreToolUse/PostToolUse/TaskStart/TaskResume/TaskCancel) → `~/Documents/Cline/Rules/Hooks/`
- **aider integration**: `.aider.conf.yml` + `.aider/CONVENTIONS.md` — no hook system, conventions auto-loaded via `read:` config
- **Interactive install menu**: `epic-harness install` (no args) shows numbered checklist; select by number (e.g. `1,3`) or `a` for all
- **Progress bar**: TTY shows animated `[====>   ] N/M filename`; non-TTY shows one-line summary per tool
- **`epic team` / `epic org`**: org-level agent team management — persistent team definitions that accumulate knowledge across projects
  - 9 CLI subcommands: `list`, `show`, `status`, `sync`, `link`, `unlink`, `delete`, `history`, `help`
  - Interactive team designer with auto stack detection (Rust/Node/Python/Go/Java)
  - Agent CRUD with mission, playbook (append-only), and history backup
  - Cross-tool sync: copies agents to `.claude/agents/{team}/` per project; `--global` for `~/.claude/agents/`
  - Project linking: `epic team link` binds team to current project; `status` shows linked teams
  - Security: path traversal prevention (`[a-zA-Z0-9_-]` allowlist), YAML injection defense (`yaml_quote`), Unicode prompt injection stripping (Plane-14, C0/C1 controls), HTML comment sanitization, ANSI escape filtering
  - Org browsing: `epic org` to browse team libraries across organizations

### Changed
- **`epic install claude` plugin cache sync**: now overwrites `~/.claude/plugins/cache/epicsagas/epic/*/` with the commands/skills/agents embedded in the binary — local changes take effect immediately without waiting for an npm publish
- **Codex skills path**: now installs to `~/.agents/skills/` (official Codex discovery path; was `~/.codex/skills/` which is not scanned)
- **Codex commands**: renamed `commands/` → `prompts/` → `~/.codex/prompts/`; invoke as `/prompts:check` etc.
- **Codex hooks**: require `features.codex_hooks = true` in `~/.codex/config.toml` (off by default); install now writes this config and warns if an existing config lacks the flag
- **Codex PostToolUse**: removed non-functional Edit/Write matchers (Codex only intercepts Bash); removed unsupported `async` flag
- Install output: replaced per-file `println!` with progress bar; errors still surfaced via `eprintln!`

### Removed
- `integrations/antigravity/` — Antigravity is an IDE-level setting; file-based install is not the right mechanism
- `install.sh` — fully superseded by `epic-harness install` Rust subcommand

## [0.1.3] — 2026-04-09

### Fixed

- Shell injection vulnerability in hook command dispatch
- Guard rule matching consistency across blocked/warned rule evaluation
- Reflect analysis correctness (session scoring, trend calculation edge cases)

## [0.1.2] — 2026-04-09

### Fixed

- Plugin install commands corrected from `/plugin` to `claude plugins` CLI syntax in all docs

## [0.1.1] — 2026-04-09

### Added

- Multi-language README for top 10 Claude Code countries (10 locales)
- npm publish step in release CI workflow
- Linux arm64 binary target in release builds
- `cargo install` and `cargo binstall` install methods documented
- Homebrew tap (`epicsagas/tap`) integration in CI and install docs

### Fixed

- Hook dispatch now checks `PATH` before falling back to Node.js scripts
- Homebrew tap path shortened to `epicsagas/tap` across all i18n READMEs
- Broken CI badge removed from all READMEs
