use std::path::PathBuf;
use std::sync::LazyLock;

use serde::Deserialize;

// ── Config Types ────────────────────────────────────

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct HarnessConfig {
    pub hook: HookConfig,
    pub scoring: ScoringConfig,
    pub evolution: EvolutionConfig,
    pub pattern: PatternConfig,
    pub model: ModelConfig,
    pub context: ContextConfig,
    pub dashboard: DashboardConfig,
    pub db: DbConfig,
    pub prompt: PromptConfig,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct ModelConfig {
    /// Model class driving threshold/injection behavior: "auto" (detect from
    /// env), "frontier", or "light".
    pub class: String,
    /// Pattern thresholds (repeated_error_min, debug_loop_min, thrash_*) are
    /// multiplied by this for frontier-class models — their lower failure
    /// rate means the same streak is a stronger signal.
    pub frontier_threshold_scale: f64,
    /// Inject template (un-synthesized) skill bodies at session start.
    /// None = per-class default (light: yes, frontier: no — generic advice
    /// is noise for frontier models; synthesized skills always inject).
    pub inject_templates: Option<bool>,
    /// Max chars injected per evolved skill.
    pub inject_per_skill_chars: usize,
    /// Max chars injected across all evolved skills per session.
    pub inject_total_chars: usize,
}

impl Default for ModelConfig {
    fn default() -> Self {
        Self {
            class: "auto".into(),
            frontier_threshold_scale: 2.0,
            inject_templates: None,
            inject_per_skill_chars: 1_600,
            inject_total_chars: 10_000,
        }
    }
}

impl ModelConfig {
    /// Resolved class: explicit config wins, else detect from env.
    pub fn resolved_class(&self) -> &'static str {
        match self.class.as_str() {
            "light" => return "light",
            "frontier" => return "frontier",
            _ => {}
        }
        // Light-class markers in common model env vars. Unknown → frontier:
        // frontier gets LESS injection, so a wrong guess degrades gracefully.
        for key in [
            "ANTHROPIC_MODEL",
            "CLAUDE_MODEL",
            "CLAUDE_CODE_MODEL",
            "OPENAI_MODEL",
        ] {
            if let Ok(m) = std::env::var(key) {
                let m = m.to_lowercase();
                if ["haiku", "flash", "mini", "nano", "small", "lite"]
                    .iter()
                    .any(|t| m.contains(t))
                {
                    return "light";
                }
            }
        }
        "frontier"
    }

    /// Whether template (un-synthesized) skill bodies should be injected.
    pub fn inject_templates(&self) -> bool {
        self.inject_templates
            .unwrap_or_else(|| self.resolved_class() == "light")
    }

    /// Threshold scaled for the model class — but ONLY when the class is
    /// explicitly configured (`class = "frontier"`). The default `auto`
    /// resolution depends on which model env vars happen to reach the
    /// short-lived hook process, so scaling on it silently halved pattern
    /// sensitivity for default users and made the same session evolve
    /// different skills on different machines. Injection behavior
    /// (`resolved_class`) still degrades gracefully on auto.
    pub fn scaled_threshold(&self, base: u64) -> u64 {
        if self.class == "frontier" {
            ((base as f64) * self.frontier_threshold_scale)
                .round()
                .max(1.0) as u64
        } else {
            base
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct ContextConfig {
    /// 기본 활성 소스 목록. 빈 배열이면 ["harness"] 와 동일.
    pub sources: Vec<String>,
    pub alcove: AlcoveConfig,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct AlcoveConfig {
    /// Alcove vault 루트 경로 (예: ~/.alcove/vaults/OSN). 비어 있으면 미설정.
    pub vault_path: String,
    /// 수집할 프로젝트 목록. 빈 배열이면 전체.
    pub projects: Vec<String>,
    /// 최대 수집 문서 수 (기본 20).
    pub max_docs: usize,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct HookConfig {
    /// Hook execution profile: "minimal" | "standard" | "strict".
    /// Env var EPIC_HOOK_PROFILE takes precedence over this value.
    pub profile: String,

    /// Show file-type-aware investigation hints after Edit/Write.
    /// Example: .rs → "Run cargo check", .ts → "Run tsc --noEmit"
    pub gateguard_hints: bool,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct ScoringConfig {
    /// Tool call scoring weights: [success, quality, cost].
    /// Must sum to approximately 1.0.
    /// - success (default 0.5): did the tool succeed? (0/1)
    /// - quality (default 0.3): output quality signals (0.0-1.0)
    /// - cost   (default 0.2): efficiency proxy (0.0-1.0)
    pub weights: [f64; 3],
    /// Share of the session score taken from independent verdicts
    /// (`evolve record-verdict`): audit, behavior probe, eval, CI.
    /// 0.0 disables blending; clamped to [0, 1]. Default 0.5. Sessions with
    /// only agent-typed verdicts use half of it (see `evolve::verdicts::trust`).
    pub verdict_weight: f64,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct EvolutionConfig {
    /// Maximum number of auto-evolved skills.
    /// Oldest skills are removed when exceeded.
    pub max_skills: usize,

    /// Number of sessions without improvement before auto-rollback
    /// to the best checkpoint.
    pub stagnation_limit: u64,

    /// Minimum absolute score increase over the rolling baseline to count as
    /// "improving" (default 0.02); this is separate from rollback degradation.
    pub improvement_threshold: f64,

    /// Minimum number of eligible reflection rounds before a proposed skill
    /// can be promoted (default 2), rather than a count of tool observations.
    pub gated_promotion_min: u64,

    /// Score degradation threshold that triggers rollback (e.g. 0.05 = 5% drop).
    pub rollback_degradation: f64,

    /// Number of recent sessions averaged for stagnation detection.
    /// Prevents outlier sessions from permanently gating improvement.
    pub stagnation_rolling_window: usize,

    /// Number of sessions a rejected skill stays in the negative feedback buffer
    /// before it is eligible for re-proposal. (SkillOpt rejected_edit_buffer)
    pub rejected_buffer_ttl: u64,

    /// Number of observations per minibatch for structural pattern analysis.
    /// (SkillOpt reflection minibatch size)
    pub minibatch_size: usize,

    /// HarnessX Tier 2.2: number of recent sessions inspected for reward-hacking.
    /// Detection requires at least this many score_history entries.
    #[serde(default = "default_reward_hacking_window")]
    pub reward_hacking_window: usize,

    /// HarnessX Tier 2.2: minimum negative slope of output_quality required
    /// (per session, over the window) to consider quality "declining".
    #[serde(default = "default_reward_hacking_quality_drop")]
    pub reward_hacking_quality_drop: f64,

    /// HarnessX Tier 2.2: minimum positive slope of execution_cost required
    /// (per session, over the window) to consider the efficiency proxy "rising".
    #[serde(default = "default_reward_hacking_cost_rise")]
    pub reward_hacking_cost_rise: f64,

    /// Skill synthesis: when true, `reflect` emits pending-synthesis manifests
    /// (failure evidence + template body) to `pending_synth.jsonl` for a host
    /// agent to upgrade via `epic-harness evolve accept-synth`. When false,
    /// skills keep their template bodies. Host-agnostic — no CLI/model pinned.
    #[serde(default = "default_llm_synthesis")]
    pub llm_synthesis: bool,

    /// Maximum pending-synthesis manifests emitted per reflect round.
    #[serde(default = "default_llm_synthesis_max_per_session")]
    pub llm_synthesis_max_per_session: usize,

    /// Holdout A/B evaluation window: while a skill's (active + holdout)
    /// session count is below this, it is eligible for holdout rotation.
    /// After the window, the with/without verdict is considered settled.
    #[serde(default = "default_attribution_eval_sessions")]
    pub attribution_eval_sessions: u64,

    /// Holdout modulus: hash(skill, date) % modulus == 0 → skill withheld
    /// for the day (~1/modulus of days). 0 disables holdout entirely
    /// (legacy behavior: every session counts as exposure).
    #[serde(default = "default_attribution_holdout_modulus")]
    pub attribution_holdout_modulus: u64,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct PatternConfig {
    /// Same error repeated this many times → repeated_same_error pattern.
    pub repeated_error_min: u64,

    /// Lookahead window for fix_then_break detection.
    pub ftb_lookahead: usize,

    /// Minimum edit→error cycles for fix_then_break detection.
    pub ftb_min_cycles: u64,

    /// Same file appearing in this many consecutive operations → long_debug_loop.
    pub debug_loop_min: u64,

    /// Minimum edit count for thrashing detection.
    pub thrash_min_edits: u64,

    /// Minimum error count for thrashing detection.
    pub thrash_min_errors: u64,

    /// Tool success rate below this → weak_tool pattern.
    pub weak_tool_rate: f64,

    /// Minimum tool observations before weak_tool detection triggers.
    pub weak_tool_min_obs: u64,

    /// File-extension success rate below this → weak_ext pattern.
    pub weak_ext_rate: f64,

    /// Minimum file-extension observations before weak_ext detection triggers.
    pub weak_ext_min_obs: u64,

    /// Error appearing this many times → high-frequency error seeding.
    pub high_freq_error_min: u64,

    /// Composite score ≥ this → skip skill seeding entirely.
    pub graduated_scope_skip: f64,

    /// Composite score ≥ this (but < skip) → moderate seeding.
    pub graduated_scope_moderate: f64,
}

// ── Defaults ────────────────────────────────────────

impl Default for HookConfig {
    fn default() -> Self {
        Self {
            profile: "standard".into(),
            // Default off: frontier models run their own verification loops;
            // static post-edit hints only add noise. Opt in via config.toml.
            gateguard_hints: false,
        }
    }
}

impl Default for ScoringConfig {
    fn default() -> Self {
        Self {
            weights: [0.5, 0.3, 0.2],
            verdict_weight: 0.5,
        }
    }
}

impl Default for EvolutionConfig {
    fn default() -> Self {
        Self {
            max_skills: 10,
            stagnation_limit: 3,
            improvement_threshold: 0.02,
            gated_promotion_min: 2,
            rollback_degradation: 0.05,
            stagnation_rolling_window: 3,
            rejected_buffer_ttl: 10,
            minibatch_size: 8,
            reward_hacking_window: default_reward_hacking_window(),
            reward_hacking_quality_drop: default_reward_hacking_quality_drop(),
            reward_hacking_cost_rise: default_reward_hacking_cost_rise(),
            llm_synthesis: default_llm_synthesis(),
            llm_synthesis_max_per_session: default_llm_synthesis_max_per_session(),
            attribution_eval_sessions: default_attribution_eval_sessions(),
            attribution_holdout_modulus: default_attribution_holdout_modulus(),
        }
    }
}

// ── LLM synthesis + attribution holdout defaults ─────

fn default_llm_synthesis() -> bool {
    true
}

fn default_llm_synthesis_max_per_session() -> usize {
    1
}

fn default_attribution_eval_sessions() -> u64 {
    12
}

fn default_attribution_holdout_modulus() -> u64 {
    3
}

// ── Reward-hacking defaults (HarnessX Tier 2.2) ─────

fn default_reward_hacking_window() -> usize {
    5
}

fn default_reward_hacking_quality_drop() -> f64 {
    0.05
}

fn default_reward_hacking_cost_rise() -> f64 {
    0.05
}

impl Default for PatternConfig {
    fn default() -> Self {
        Self {
            repeated_error_min: 3,
            ftb_lookahead: 3,
            ftb_min_cycles: 2,
            debug_loop_min: 5,
            thrash_min_edits: 3,
            thrash_min_errors: 3,
            weak_tool_rate: 0.6,
            weak_tool_min_obs: 5,
            weak_ext_rate: 0.5,
            weak_ext_min_obs: 3,
            high_freq_error_min: 5,
            graduated_scope_skip: 0.95,
            graduated_scope_moderate: 0.80,
        }
    }
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            sources: vec!["harness".into()],
            alcove: AlcoveConfig::default(),
        }
    }
}

impl Default for AlcoveConfig {
    fn default() -> Self {
        Self {
            vault_path: String::new(),
            projects: vec![],
            max_docs: 20,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct DashboardConfig {
    /// Port for the dashboard web server (default: 7700).
    /// Set to 0 to disable auto-launch on session start.
    pub port: u16,

    /// Automatically open the dashboard browser on first session start.
    pub auto_open: bool,
}

impl Default for DashboardConfig {
    fn default() -> Self {
        Self {
            port: 7700,
            auto_open: true,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct PromptConfig {
    /// Master switch for the UserPromptSubmit hook. Off by default (ADR 0008).
    pub enabled: bool,
    /// Hard cap on the injected context, in chars. Clamped to 200..=4000.
    pub max_chars: usize,
    /// Memories to recall per prompt. 0 disables recall. Clamped to 0..=5.
    pub recall_limit: usize,
    /// In-process budget from hook entry to end of recall, in ms. Clamped to 50..=2000.
    pub timeout_ms: u64,
}

impl Default for PromptConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_chars: 1_500,
            recall_limit: 3,
            timeout_ms: 250,
        }
    }
}

impl PromptConfig {
    pub fn max_chars(&self) -> usize {
        self.max_chars.clamp(200, 4_000)
    }

    pub fn recall_limit(&self) -> usize {
        self.recall_limit.min(5)
    }

    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms.clamp(50, 2_000)
    }
}

/// Supported database drivers.
const SUPPORTED_DRIVERS: &[&str] = &["sqlite", "postgres", "mysql"];

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct DbConfig {
    /// Database driver: "sqlite" | "postgres" | "mysql".
    /// Requires corresponding Cargo feature flag for non-sqlite drivers.
    pub driver: String,

    /// Connection URL for harness.db.
    /// Empty = default path (sqlite:~/.harness/harness.db).
    /// For PostgreSQL: postgres://user:pass@host:port/dbname
    /// For MySQL: mysql://user:pass@host:port/dbname
    pub harness_url: String,

    /// Connection URL for memory.db.
    /// Empty = default path (sqlite:~/.harness/memory.db).
    pub memory_url: String,

    /// Maximum number of connections in the pool.
    pub max_connections: u32,

    /// TLS mode for non-sqlite connections:
    /// - "prefer": try TLS, fall back to plain (default)
    /// - "require": TLS required, connection fails without it
    /// - "disable": no TLS
    pub tls_mode: String,

    /// Delete observations older than this many days, swept once per day at
    /// the end of `reflect`. `0` disables retention and keeps every row.
    ///
    /// Observations accumulate at roughly 20 MB per active week per project
    /// and nothing older than the analysis window is read, so the default
    /// bounds the store without touching any data reflection still consults.
    pub obs_retention_days: u64,
}

impl Default for DbConfig {
    fn default() -> Self {
        Self {
            driver: "sqlite".into(),
            harness_url: String::new(),
            memory_url: String::new(),
            max_connections: 5,
            tls_mode: "prefer".into(),
            obs_retention_days: 90,
        }
    }
}

// ── Global Config Instance ──────────────────────────

// Unit tests skip reading config.toml so a developer's real file cannot change
// outcomes; env overrides, validation and driver auto-correct still apply.
pub static CONFIG: LazyLock<HarnessConfig> = LazyLock::new(|| {
    if cfg!(test) {
        finish_config(HarnessConfig::default())
    } else {
        load_config()
    }
});

fn harness_dir() -> PathBuf {
    crate::shared::paths::harness_root()
}

/// Load config from `~/.harness/config.toml`.
/// Returns defaults if file is missing or malformed.
fn load_config() -> HarnessConfig {
    let path = harness_dir().join("config.toml");
    // Every branch ends in the same validate/override steps, so a missing or
    // unreadable file never bypasses HARNESS_DB_URL / HARNESS_MEM_URL.
    let cfg = match std::fs::read_to_string(&path) {
        Ok(content) => toml::from_str(&content).unwrap_or_else(|e| {
            eprintln!(
                "[epic-harness] warning: failed to parse {}: {} — using defaults",
                path.display(),
                e
            );
            HarnessConfig::default()
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => HarnessConfig::default(),
        Err(e) => {
            eprintln!(
                "[epic-harness] warning: failed to read {}: {} — using defaults",
                path.display(),
                e
            );
            HarnessConfig::default()
        }
    };
    finish_config(cfg)
}

/// Validate, then apply env overrides and the URL-driven driver correction.
fn finish_config(mut cfg: HarnessConfig) -> HarnessConfig {
    validate_config(&mut cfg);

    apply_env_overrides(&mut cfg);
    auto_correct_driver_from_url(&mut cfg);

    cfg
}

/// Apply environment variable overrides to database URLs.
/// HARNESS_DB_URL overrides `db.harness_url`, HARNESS_MEM_URL overrides `db.memory_url`.
fn apply_env_overrides(cfg: &mut HarnessConfig) {
    apply_url_overrides(
        cfg,
        std::env::var("HARNESS_DB_URL").ok(),
        std::env::var("HARNESS_MEM_URL").ok(),
    );
}

/// Apply URL overrides from explicit values (testable without env vars).
fn apply_url_overrides(cfg: &mut HarnessConfig, db_url: Option<String>, mem_url: Option<String>) {
    if let Some(url) = db_url {
        cfg.db.harness_url = url;
    }
    if let Some(url) = mem_url {
        cfg.db.memory_url = url;
    }
}

/// Auto-correct `db.driver` to match the URL scheme after env var overrides.
fn auto_correct_driver_from_url(cfg: &mut HarnessConfig) {
    let url = &cfg.db.harness_url;
    if url.is_empty() {
        return;
    }
    let detected_driver = if url.starts_with("postgres:") || url.starts_with("postgresql:") {
        "postgres"
    } else if url.starts_with("mysql:") {
        "mysql"
    } else if url.starts_with("sqlite:") {
        "sqlite"
    } else {
        return;
    };
    cfg.db.driver = detected_driver.to_string();
}

// ── Validation ───────────────────────────────────────

/// Cross-validate `driver` against URL scheme. Warn and correct on mismatch.
fn cross_validate_driver(driver: &mut String, url: &str) {
    if url.is_empty() {
        // Empty URL defaults to sqlite: — if driver says otherwise, warn.
        if *driver != "sqlite" {
            eprintln!(
                "[harness] db.driver = '{driver}' but URL is empty — will default to SQLite. \
                 Set URL to a {driver}:// connection string or change driver to 'sqlite'.",
            );
            *driver = "sqlite".into();
        }
        return;
    }
    let detected =
        crate::store::pool::DbType::from_url(url).unwrap_or(crate::store::pool::DbType::Sqlite);
    let detected_name = detected.name();
    if detected_name != driver.as_str() {
        eprintln!(
            "[harness] db.driver = '{driver}' but URL scheme is '{detected_name}:' — correcting driver to '{detected_name}'",
        );
        *driver = detected_name.to_string();
    }
}

fn validate_config(cfg: &mut HarnessConfig) {
    let w = cfg.scoring.weights;
    let sum: f64 = w.iter().sum();
    if w.iter().any(|v| *v < 0.0) || sum.abs() < f64::EPSILON {
        eprintln!(
            "[epic-harness] warning: scoring weights contain negative values — using defaults"
        );
    } else if (sum - 1.0).abs() > 0.15 {
        eprintln!(
            "[epic-harness] warning: scoring weights sum to {:.3} (expected ~1.0) — scores may be unreliable",
            sum
        );
    }

    // Validate db.driver
    let driver = cfg.db.driver.to_lowercase();
    if !SUPPORTED_DRIVERS.contains(&driver.as_str()) {
        eprintln!(
            "[harness] unsupported db.driver: '{}', supported: {:?} — correcting to 'sqlite'",
            cfg.db.driver, SUPPORTED_DRIVERS
        );
        cfg.db.driver = "sqlite".into();
    } else {
        cfg.db.driver = driver;
    }

    // Cross-validate db.driver against URL schemes
    cross_validate_driver(&mut cfg.db.driver, &cfg.db.harness_url);
    // Warn if memory_url is explicitly set but its scheme differs from driver.
    // Do NOT correct driver — memory_url defaults to SQLite when empty.
    if !cfg.db.memory_url.is_empty()
        && let Ok(detected) = crate::store::pool::DbType::from_url(&cfg.db.memory_url)
    {
        let detected_name = detected.name();
        if detected_name != cfg.db.driver {
            eprintln!(
                "[harness] db.memory_url scheme is '{detected_name}:' but db.driver is '{}' — \
                     ensure both databases use the same backend or set memory_url explicitly",
                cfg.db.driver,
            );
        }
    }

    // Validate TLS mode
    match cfg.db.tls_mode.as_str() {
        "prefer" | "require" | "disable" => {}
        other => {
            eprintln!(
                "[harness] unsupported db.tls_mode: '{other}', supported: prefer/require/disable — correcting to 'prefer'"
            );
            cfg.db.tls_mode = "prefer".into();
        }
    }

    if cfg.db.max_connections == 0 {
        cfg.db.max_connections = 5;
    }
}

// ── Default Config Template ─────────────────────────

static HARNESS_MD: &str = include_str!("../integrations/common/HARNESS.md");

/// Ensure `~/.harness/config.toml` (write-once) and `HARNESS.md` (synced) exist.
/// Called from the resume hook on session start so a plugin-only install works
/// without the deprecated `install` subcommand.
pub fn ensure_global_config() {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| "/tmp".to_string());
    ensure_global_config_in(PathBuf::from(&home).join(".harness"));
}

/// Inner form taking an explicit harness dir, so it is unit-testable without
/// touching the real `HOME`. Idempotent: config.toml is write-once, HARNESS.md
/// is rewritten only when its content is missing or stale.
fn ensure_global_config_in(harness_dir: PathBuf) {
    let _ = std::fs::create_dir_all(&harness_dir);

    // config.toml: write-once (never overwrites user edits)
    let config_path = harness_dir.join("config.toml");
    if !config_path.exists() {
        let _ = std::fs::write(&config_path, default_config_template());
    }

    // HARNESS.md: sync only when missing or stale — avoids rewriting the same
    // file every session while still updating it across binary upgrades.
    let harness_md_path = harness_dir.join("HARNESS.md");
    let stale = match std::fs::read_to_string(&harness_md_path) {
        Ok(existing) => existing != HARNESS_MD,
        Err(_) => true,
    };
    if stale {
        let _ = std::fs::write(&harness_md_path, HARNESS_MD);
    }
}

/// Returns a commented default config suitable for writing to `~/.harness/config.toml`.
#[allow(dead_code)] // Used by epic config init CLI command
pub fn default_config_template() -> &'static str {
    r#"# epic-harness global configuration
# Location: ~/.harness/config.toml
# Priority: env var (EPIC_HOOK_PROFILE) > this file > hardcoded defaults

# ── Hook execution ──────────────────────────────────
[hook]
# Hook execution profile: "minimal" | "standard" | "strict"
#   minimal  — guard, observe, resume (lowest overhead)
#   standard — above + polish, reflect, snapshot (recommended)
#   strict   — all hooks + future strict-only checks
# Override: EPIC_HOOK_PROFILE env var takes precedence over this value.
profile = "standard"

# Show file-type-aware investigation hints after Edit/Write (default false).
# When true, outputs concrete verification questions like:
#   .rs → "Run cargo check after this change"
#   .ts → "Verify type compatibility — run tsc --noEmit"
# Off by default: models already run their own verification loops, so the
# static hints mostly add noise. Enable if you want the extra nudges.
gateguard_hints = false

# ── Scoring weights ─────────────────────────────────
[scoring]
# Tool call composite score weights: [success, quality, cost]
# Must sum to approximately 1.0.
#   success — did the tool succeed? (0/1)
#   quality — output quality signals (0.0-1.0), e.g. warnings, empty output
#   cost    — efficiency proxy (0.0-1.0), e.g. output size
weights = [0.5, 0.3, 0.2]
# Share of the session score taken from independent verdicts recorded with
# `epic-harness evolve record-verdict` (audit, behavior probe, eval, CI).
# 0.0 turns blending off. Sessions without verdicts keep the tool score.
# Verdicts an agent typed count half as much as results the binary derived
# itself (`epic eval`, `record-verdict --source ci --pr`).
verdict_weight = 0.5

# ── Evolution system ────────────────────────────────
[evolution]
# Maximum number of auto-evolved skills.
# Oldest skills are removed when this limit is exceeded.
max_skills = 10

# Number of consecutive sessions without improvement before auto-rollback
# to the best checkpoint. Set higher to tolerate temporary plateaus.
stagnation_limit = 3

# Minimum score improvement ratio to count as "improving".
# 0.02 = 2% improvement needed per session to avoid stagnation.
improvement_threshold = 0.02

# Minimum session observations before a skill can be promoted.
# Prevents premature skill creation from single successes.
# A skill must be observed this many times across sessions before being created.
gated_promotion_min = 2

# Score degradation threshold that triggers evolved-skill rollback.
# 0.05 = 5% drop from best_score triggers rollback.
# rollback_degradation = 0.05

# Number of recent sessions used for rolling-average stagnation check.
# stagnation_rolling_window = 3

# Number of sessions a rejected skill stays in the negative feedback buffer
# before it becomes eligible for re-proposal. Set higher for conservative evolution.
# rejected_buffer_ttl = 10

# Number of observations per minibatch for structural pattern analysis.
# Larger batches find more structural patterns but need more observations.
# minibatch_size = 8

# Reward-hacking detection (HarnessX Tier 2.2). Flags the evolution when
# the efficiency proxy (execution_cost) is rising while the quality proxy
# (output_quality) is declining over the window — a sign the metric is
# being gamed rather than outcomes improved. In this codebase
# execution_cost is an efficiency proxy where HIGHER = BETTER.
# reward_hacking_window = 5
# reward_hacking_quality_drop = 0.05
# reward_hacking_cost_rise = 0.05

# ── Pattern detection (power-user) ──────────────────
# These thresholds control when failure patterns are detected.
# Defaults work well for most projects — only adjust if you have
# specific tuning needs.
[pattern]
# Same error repeated this many consecutive times → repeated_same_error
# repeated_error_min = 3

# Edit succeeds → build/test fails → edit again cycle detection
# ftb_lookahead = 3
# ftb_min_cycles = 2

# Same file appearing in this many consecutive operations → long_debug_loop
# debug_loop_min = 5

# Edit ↔ Error alternating on the same file → thrashing
# thrash_min_edits = 3
# thrash_min_errors = 3

# Tool success rate below this threshold → weak_tool pattern
# weak_tool_rate = 0.6
# weak_tool_min_obs = 5

# File-extension success rate below this threshold → weak_ext pattern
# weak_ext_rate = 0.5
# weak_ext_min_obs = 3

# Error appearing this many times in a session → high-frequency error seeding
# high_freq_error_min = 5

# Graduated scope: composite score thresholds for seeding intensity
# ≥ skip  → no skill generation
# ≥ moderate → only weak-tool proposals
# < moderate → full seeding
# graduated_scope_skip = 0.95
# graduated_scope_moderate = 0.80

# ── Model class ──────────────────────────────────────
# Scales pattern thresholds and skill injection for the model in use.
# class: "auto" (detect from ANTHROPIC_MODEL/CLAUDE_MODEL/etc.), "frontier",
# or "light".
[model]
# class = "auto"
# Frontier failure streaks are stronger signals — raise pattern thresholds.
# frontier_threshold_scale = 2.0
# Frontier models get only synthesized skill bodies injected (generic
# template advice is noise); light models also get templates. Set true/false
# to override per-class default.
# inject_templates = true
# inject_per_skill_chars = 1600
# inject_total_chars = 10000

# ── Context sources ──────────────────────────────────
[context]
# Default sources included in reflect --context output.
# "harness" is always included. Add "claude-session", "alcove", or "all".
sources = ["harness"]

[context.alcove]
# Path to Alcove vault root (e.g. ~/.alcove/vaults/MyOrg).
# Leave empty if Alcove is not used.
vault_path = ""
# Projects to include (empty = all projects in vault).
projects = []
# Maximum number of documents to collect.
max_docs = 20

# ── Dashboard ─────────────────────────────────────────
[dashboard]
# Port for the dashboard web server.
# Set to 0 to disable auto-launch on session start.
# port = 7700

# Automatically open the browser on first session start.
# auto_open = true

# ── Prompt hook ───────────────────────────────────────
[prompt]
# Task-scoped skill and memory context on every user prompt (Claude Code
# UserPromptSubmit). Off by default; see docs/adr/0008-prompt-hook-opt-in.md.
# Read-only: it never writes memory.db. Needs profile "standard" or above.
# enabled = false

# Hard cap on the injected context, in chars (200-4000).
# max_chars = 1500

# Memories recalled per prompt (0-5). 0 disables recall.
# recall_limit = 3

# In-process budget in ms from hook entry to end of recall (50-2000).
# timeout_ms = 250

# ── Database ──────────────────────────────────────────
[db]
# Database driver: "sqlite" | "postgres" | "mysql".
# Non-sqlite drivers require the corresponding Cargo feature flag.
#   cargo build --features postgres
#   cargo build --features mysql
driver = "sqlite"

# Connection URL for harness.db (operational data).
# SQLite: empty = default path (~/.harness/harness.db)
# PostgreSQL: postgres://user:pass@host:5432/dbname?sslmode=require
# MySQL: mysql://user:pass@host:3306/dbname
# Override: HARNESS_DB_URL env var takes precedence over this value.
harness_url = ""

# Connection URL for memory.db (knowledge graph).
# Same URL format as harness_url.
# Override: HARNESS_MEM_URL env var takes precedence over this value.
memory_url = ""

# Maximum number of connections per pool.
max_connections = 5

# TLS mode for postgres/mysql connections:
#   "prefer"  — try TLS, fall back to plain (default)
#   "require" — TLS required, connection fails without it
#   "disable" — no TLS (for local development only)
tls_mode = "prefer"
"#
}

// ── Tests ───────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let c = HarnessConfig::default();
        assert_eq!(c.hook.profile, "standard");
        assert!(!c.hook.gateguard_hints);
        assert_eq!(c.scoring.weights, [0.5, 0.3, 0.2]);
        assert_eq!(c.evolution.max_skills, 10);
        assert_eq!(c.evolution.stagnation_limit, 3);
        assert_eq!(c.evolution.gated_promotion_min, 2);
        assert_eq!(c.evolution.stagnation_rolling_window, 3);
        assert_eq!(c.evolution.rejected_buffer_ttl, 10);
        assert_eq!(c.evolution.minibatch_size, 8);
        assert_eq!(c.evolution.reward_hacking_window, 5);
        assert!((c.evolution.reward_hacking_quality_drop - 0.05).abs() < f64::EPSILON);
        assert!((c.evolution.reward_hacking_cost_rise - 0.05).abs() < f64::EPSILON);
        assert_eq!(c.pattern.repeated_error_min, 3);
        assert_eq!(c.pattern.graduated_scope_skip, 0.95);
        assert!((c.pattern.weak_ext_rate - 0.5).abs() < f64::EPSILON);
        assert_eq!(c.pattern.weak_ext_min_obs, 3);
        assert_eq!(c.db.driver, "sqlite");
        assert!(c.db.harness_url.is_empty());
        assert!(c.db.memory_url.is_empty());
        assert_eq!(c.db.max_connections, 5);
        assert_eq!(c.db.tls_mode, "prefer");
        assert_eq!(c.model.class, "auto");
        assert!((c.model.frontier_threshold_scale - 2.0).abs() < f64::EPSILON);
        assert!(c.model.inject_templates.is_none());
        assert_eq!(c.model.inject_per_skill_chars, 1_600);
        assert_eq!(c.model.inject_total_chars, 10_000);
    }

    #[test]
    #[serial_test::serial]
    fn model_class_detection_and_scaling() {
        let mut m = ModelConfig {
            class: "light".into(),
            ..Default::default()
        };
        // Explicit class wins over env.
        assert_eq!(m.resolved_class(), "light");
        assert!(m.inject_templates(), "light default injects templates");
        assert_eq!(m.scaled_threshold(3), 3, "light keeps base thresholds");

        m.class = "frontier".into();
        assert_eq!(m.resolved_class(), "frontier");
        assert!(!m.inject_templates(), "frontier default skips templates");
        assert!(m.inject_templates.is_none());
        assert_eq!(m.scaled_threshold(3), 6, "frontier scales base by 2.0");
        assert_eq!(m.scaled_threshold(0), 1, "scaled threshold floors at 1");

        // Light marker in env (auto class).
        m.class = "auto".into();
        unsafe { std::env::set_var("ANTHROPIC_MODEL", "claude-haiku-4-5") };
        assert_eq!(m.resolved_class(), "light");
        unsafe { std::env::set_var("ANTHROPIC_MODEL", "claude-opus-5") };
        assert_eq!(m.resolved_class(), "frontier");
        unsafe { std::env::remove_var("ANTHROPIC_MODEL") };
        assert_eq!(
            m.resolved_class(),
            "frontier",
            "unknown defaults to frontier"
        );

        // Explicit override still beats env.
        m.class = "light".into();
        unsafe { std::env::set_var("ANTHROPIC_MODEL", "claude-opus-5") };
        assert_eq!(m.resolved_class(), "light");
        unsafe { std::env::remove_var("ANTHROPIC_MODEL") };
    }

    #[test]
    fn partial_config_uses_defaults() {
        let toml = r#"
[hook]
profile = "minimal"
"#;
        let c: HarnessConfig = toml::from_str(toml).unwrap();
        assert_eq!(c.hook.profile, "minimal");
        assert!(!c.hook.gateguard_hints); // default
        assert_eq!(c.scoring.weights, [0.5, 0.3, 0.2]); // default
        assert_eq!(c.evolution.max_skills, 10); // default
    }

    #[test]
    fn empty_config_uses_all_defaults() {
        let c: HarnessConfig = toml::from_str("").unwrap();
        assert_eq!(c.hook.profile, "standard");
        assert_eq!(c.scoring.weights, [0.5, 0.3, 0.2]);
    }

    #[test]
    fn full_custom_config() {
        let toml = r#"
[hook]
profile = "strict"
gateguard_hints = false

[scoring]
weights = [0.7, 0.2, 0.1]

[evolution]
max_skills = 5
stagnation_limit = 5
improvement_threshold = 0.10
gated_promotion_min = 5

[pattern]
repeated_error_min = 5
debug_loop_min = 8
graduated_scope_skip = 0.95
"#;
        let c: HarnessConfig = toml::from_str(toml).unwrap();
        assert_eq!(c.hook.profile, "strict");
        assert!(!c.hook.gateguard_hints);
        assert_eq!(c.scoring.weights, [0.7, 0.2, 0.1]);
        assert_eq!(c.evolution.max_skills, 5);
        assert_eq!(c.evolution.stagnation_limit, 5);
        assert_eq!(c.evolution.gated_promotion_min, 5);
        assert_eq!(c.pattern.repeated_error_min, 5);
        assert_eq!(c.pattern.debug_loop_min, 8);
        assert_eq!(c.pattern.graduated_scope_skip, 0.95);
    }

    #[test]
    fn invalid_toml_falls_back_to_defaults() {
        let result: Result<HarnessConfig, _> = toml::from_str("not valid toml!!!");
        assert!(result.is_err());
        // load_config() would catch this and return defaults
        let c = HarnessConfig::default();
        assert_eq!(c.hook.profile, "standard");
    }

    #[test]
    fn context_config_defaults() {
        let c = ContextConfig::default();
        assert_eq!(c.sources, vec!["harness".to_string()]);
        assert_eq!(c.alcove.max_docs, 20);
    }

    #[test]
    fn context_config_from_toml() {
        let toml = r#"
[context]
sources = ["harness", "alcove"]
[context.alcove]
vault_path = "/tmp/vault"
max_docs = 5
"#;
        let c: HarnessConfig = toml::from_str(toml).unwrap();
        assert_eq!(
            c.context.sources,
            vec!["harness".to_string(), "alcove".to_string()]
        );
        assert_eq!(c.context.alcove.vault_path, "/tmp/vault");
        assert_eq!(c.context.alcove.max_docs, 5);
    }

    #[test]
    fn alcove_config_empty_vault_path() {
        let c = AlcoveConfig::default();
        assert!(c.vault_path.is_empty());
    }

    #[test]
    fn template_includes_context_section() {
        let template = default_config_template();
        assert!(template.contains("[context]"));
    }

    #[test]
    fn template_includes_db_section() {
        let template = default_config_template();
        assert!(template.contains("[db]"));
        let c: HarnessConfig = toml::from_str(template).unwrap();
        assert_eq!(c.db.driver, "sqlite");
        assert_eq!(c.db.max_connections, 5);
        assert_eq!(c.db.tls_mode, "prefer");
    }

    #[test]
    fn cfg_prompt_defaults_and_clamps() {
        let c = HarnessConfig::default();
        assert!(!c.prompt.enabled);
        assert_eq!(c.prompt.max_chars(), 1_500);
        assert_eq!(c.prompt.recall_limit(), 3);
        assert_eq!(c.prompt.timeout_ms(), 250);

        let c: HarnessConfig = toml::from_str(
            "[prompt]\nenabled = true\nmax_chars = 10\ntimeout_ms = 0\nrecall_limit = 99\nunknown = 1\n",
        )
        .unwrap();
        assert!(c.prompt.enabled);
        assert_eq!(c.prompt.max_chars(), 200);
        assert_eq!(c.prompt.timeout_ms(), 50);
        assert_eq!(c.prompt.recall_limit(), 5);
        let c: HarnessConfig =
            toml::from_str("[prompt]\nmax_chars = 99999\ntimeout_ms = 99999\n").unwrap();
        assert_eq!(c.prompt.max_chars(), 4_000);
        assert_eq!(c.prompt.timeout_ms(), 2_000);
    }

    #[test]
    fn evolution_config_ignores_removed_floor_key() {
        let c: HarnessConfig =
            toml::from_str("[evolution]\nrollback_best_floor = 0.5\nmax_skills = 7\n").unwrap();
        assert_eq!(c.evolution.max_skills, 7);
        assert_eq!(c.evolution.rollback_degradation, 0.05);
    }

    #[test]
    fn template_has_no_rollback_best_floor() {
        assert!(!default_config_template().contains("rollback_best_floor"));
    }

    #[test]
    fn template_is_valid_toml() {
        let template = default_config_template();
        let c: HarnessConfig = toml::from_str(template).unwrap();
        assert_eq!(c.hook.profile, "standard");
        assert!(!c.hook.gateguard_hints);
        assert_eq!(c.scoring.weights, [0.5, 0.3, 0.2]);
        assert_eq!(c.evolution.max_skills, 10);
    }

    #[test]
    fn validate_weights_ok() {
        let mut c = HarnessConfig::default();
        validate_config(&mut c); // should not panic or warn
    }

    #[test]
    fn validate_weights_negative_warns() {
        let mut c = HarnessConfig {
            scoring: ScoringConfig {
                weights: [-0.5, 0.3, 0.2],
                ..Default::default()
            },
            ..Default::default()
        };
        validate_config(&mut c); // warns but does not panic
    }

    #[test]
    fn validate_weights_bad_sum_warns() {
        let mut c = HarnessConfig {
            scoring: ScoringConfig {
                weights: [5.0, 3.0, 2.0],
                ..Default::default()
            },
            ..Default::default()
        };
        validate_config(&mut c); // warns but does not panic
    }

    #[test]
    fn validate_driver_accepts_sqlite() {
        let mut c = HarnessConfig {
            db: DbConfig {
                driver: "sqlite".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        validate_config(&mut c);
        assert_eq!(c.db.driver, "sqlite");
    }

    #[test]
    fn validate_driver_accepts_postgres() {
        let mut c = HarnessConfig {
            db: DbConfig {
                driver: "postgres".into(),
                harness_url: "postgres://u:p@localhost/db".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        validate_config(&mut c);
        assert_eq!(c.db.driver, "postgres");
    }

    #[test]
    fn validate_driver_accepts_mysql() {
        let mut c = HarnessConfig {
            db: DbConfig {
                driver: "mysql".into(),
                harness_url: "mysql://u:p@localhost/db".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        validate_config(&mut c);
        assert_eq!(c.db.driver, "mysql");
    }

    #[test]
    fn validate_driver_rejects_unknown() {
        let mut c = HarnessConfig {
            db: DbConfig {
                driver: "oracle".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        validate_config(&mut c);
        assert_eq!(c.db.driver, "sqlite"); // corrected
    }

    #[test]
    fn validate_tls_mode_accepts_valid() {
        for mode in &["prefer", "require", "disable"] {
            let mut c = HarnessConfig {
                db: DbConfig {
                    tls_mode: mode.to_string(),
                    ..Default::default()
                },
                ..Default::default()
            };
            validate_config(&mut c);
            assert_eq!(c.db.tls_mode, *mode);
        }
    }

    #[test]
    fn validate_tls_mode_rejects_invalid() {
        let mut c = HarnessConfig {
            db: DbConfig {
                tls_mode: "always".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        validate_config(&mut c);
        assert_eq!(c.db.tls_mode, "prefer"); // corrected
    }

    #[test]
    fn cross_validate_driver_postgres_without_url_corrects_to_sqlite() {
        let mut c = HarnessConfig {
            db: DbConfig {
                driver: "postgres".into(),
                // harness_url and memory_url are empty (defaults)
                ..Default::default()
            },
            ..Default::default()
        };
        validate_config(&mut c);
        assert_eq!(c.db.driver, "sqlite"); // corrected: no URL → sqlite
    }

    #[test]
    fn cross_validate_driver_scheme_mismatch_corrects() {
        let mut c = HarnessConfig {
            db: DbConfig {
                driver: "sqlite".into(),
                harness_url: "postgres://u:p@localhost/db".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        validate_config(&mut c);
        assert_eq!(c.db.driver, "postgres"); // corrected to match URL scheme
    }

    #[test]
    fn cross_validate_driver_matches_url_scheme() {
        let mut c = HarnessConfig {
            db: DbConfig {
                driver: "postgres".into(),
                harness_url: "postgres://u:p@localhost/db".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        validate_config(&mut c);
        assert_eq!(c.db.driver, "postgres"); // unchanged
    }

    #[test]
    fn apply_url_overrides_sets_values() {
        let mut cfg = HarnessConfig::default();
        cfg.db.harness_url = String::new();
        cfg.db.memory_url = String::new();

        apply_url_overrides(
            &mut cfg,
            Some("postgres://testhost/db".into()),
            Some("postgres://testhost/mem".into()),
        );

        assert_eq!(cfg.db.harness_url, "postgres://testhost/db");
        assert_eq!(cfg.db.memory_url, "postgres://testhost/mem");
    }

    #[test]
    fn apply_url_overrides_preserves_existing_when_none() {
        let mut cfg = HarnessConfig::default();
        cfg.db.harness_url = "sqlite:test.db".to_string();
        cfg.db.memory_url = "sqlite:mem.db".to_string();

        apply_url_overrides(&mut cfg, None, None);

        assert_eq!(cfg.db.harness_url, "sqlite:test.db");
        assert_eq!(cfg.db.memory_url, "sqlite:mem.db");
    }

    #[test]
    fn auto_correct_driver_matches_url_scheme() {
        let mut cfg = HarnessConfig::default();
        cfg.db.driver = "sqlite".to_string();
        cfg.db.harness_url = "postgres://testhost/db".to_string();

        auto_correct_driver_from_url(&mut cfg);

        assert_eq!(cfg.db.driver, "postgres");
    }

    fn scratch_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("eh-ensure-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn config_toml_is_write_once() {
        let dir = scratch_dir("toml");
        ensure_global_config_in(dir.clone());

        // First run writes the default template.
        let config = std::fs::read_to_string(dir.join("config.toml")).unwrap();
        assert!(
            config.contains("[hook]"),
            "default config should be written"
        );

        // A user edit must survive a second run (write-once).
        std::fs::write(dir.join("config.toml"), "# user edited").unwrap();
        ensure_global_config_in(dir.clone());
        assert_eq!(
            std::fs::read_to_string(dir.join("config.toml")).unwrap(),
            "# user edited",
            "config.toml must not be overwritten once it exists"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn harness_md_syncs_only_when_stale() {
        let dir = scratch_dir("md");
        std::fs::create_dir_all(&dir).unwrap();

        // Stale content is replaced with the embedded template.
        std::fs::write(dir.join("HARNESS.md"), "stale").unwrap();
        ensure_global_config_in(dir.clone());
        assert_eq!(
            std::fs::read_to_string(dir.join("HARNESS.md")).unwrap(),
            HARNESS_MD,
            "stale HARNESS.md must be synced"
        );

        // Already-current content is left untouched on the next run (idempotent).
        let before = std::fs::read_to_string(dir.join("HARNESS.md")).unwrap();
        ensure_global_config_in(dir.clone());
        assert_eq!(
            std::fs::read_to_string(dir.join("HARNESS.md")).unwrap(),
            before,
            "already-current HARNESS.md must not be rewritten"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Outer half: re-run this binary with HARNESS_DIR pointing at a config
    /// that overrides a threshold, and require the probe below to still see
    /// the default (CONFIG is a process-wide static, so it needs a fresh process).
    #[test]
    fn config_ignores_config_file_in_unit_tests() {
        let dir = scratch_dir("probe");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), "[model]\ninject_total_chars = 1\n").unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["config_probe_inner", "--nocapture"])
            .env("HARNESS_DIR", &dir)
            .env("EPIC_CONFIG_PROBE", "1")
            .env("HARNESS_DB_URL", "postgres://localhost/synthetic")
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "probe failed: {stdout}");
        assert!(stdout.contains("1 passed"), "probe did not run: {stdout}");
    }

    #[test]
    fn config_probe_inner() {
        if std::env::var_os("EPIC_CONFIG_PROBE").is_none() {
            return;
        }
        // config.toml is not read, but env overrides and driver auto-correct still run.
        assert_eq!(CONFIG.model.inject_total_chars, 10_000);
        assert_eq!(CONFIG.db.harness_url, "postgres://localhost/synthetic");
        assert_eq!(CONFIG.db.driver, "postgres");
    }
}
