//! Configurable dev tools (gitleaks, ruff, cargo-audit, generic): definitions declared in the app
//! settings, argv building (never a shell), report parsers (secret values are never copied) and the
//! report store. Pure: the process runner is `toolrun`.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};

pub const MAX_TOOLS: usize = 32;
pub const MAX_RAW: usize = 64 * 1024;
pub const MAX_EACH_FILES: usize = 50;
pub const KEEP_REPORTS: usize = 60;
pub const DEFAULT_TIMEOUT: u64 = 120;
/// The gitleaks preset's timeout: a cold scan of a whole dev tree took 104 s.
pub const GITLEAKS_TIMEOUT: u64 = 600;
const MAX_TIMEOUT: u64 = 1800;
const MAX_FINDINGS: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    Gitleaks,
    Ruff,
    CargoAudit,
    Raw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Files a session touched.
    Files,
    /// One project folder.
    Project,
    /// Every code root.
    All,
    /// Exactly one run, whatever the code roots are: for tools that scan a fixed place by themselves.
    /// `{root}`, `{target}` and `{targets}` all resolve to the working folder (first code root, else home).
    Once,
}

/// A tool as declared in the settings. Placeholders in `args`: `{root}` (the folder), `{target}` (one
/// file per process when the scope is `Files`, else the folder) and `{targets}` (every file as separate
/// arguments when the scope is `Files`, else the folder).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ToolDef {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub format: Format,
    pub scopes: Vec<Scope>,
    pub timeout_secs: u64,
    /// Run on the touched files when a session ends.
    pub auto_run: bool,
}

impl Default for ToolDef {
    fn default() -> Self {
        ToolDef {
            id: String::new(),
            name: String::new(),
            command: String::new(),
            args: Vec::new(),
            format: Format::Raw,
            scopes: vec![Scope::Project, Scope::All],
            timeout_secs: DEFAULT_TIMEOUT,
            auto_run: false,
        }
    }
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Placeholder in `args` for the path of [`GITLEAKS_CONFIG`], written by the app in its data folder.
pub const GITLEAKS_CONFIG_ARG: &str = "{gitleaks-config}";

/// The gitleaks preset's config: the default rules, minus dependency, build and generated folders.
/// gitleaks skips an allowlisted folder without walking it, which keeps a scan of a whole dev tree fast.
pub const GITLEAKS_CONFIG: &str = r#"# Written by AI-Interact for its gitleaks preset. Rewritten before each run.
[extend]
useDefault = true

[[allowlists]]
description = "dependencies, build output and generated caches"
paths = ['''(^|[\\/])(node_modules|target|\.venv|venv|dist|build|\.git|__pycache__|_artifacts|\.flatpak-builder|graphify-out|\.graphify-venv)([\\/]|$)''']
"#;

/// gitleaks preset arguments before the config and the size limit (0.2.0): upgraded when left unchanged.
const OLD_GITLEAKS_ARGS: &[&str] =
    &["dir", "{target}", "--no-banner", "--redact", "--exit-code", "0", "--report-format", "json", "--report-path", "-", "--log-level", "error"];

/// Gives a preset still holding the arguments of an older version the current ones, and a gitleaks preset
/// still at the old 120 s timeout the current one. Edited tools (other arguments or timeout) are kept.
pub fn upgrade_presets(tools: &mut [ToolDef]) {
    let current = presets();
    let Some(gl) = current.iter().find(|p| p.id == "gitleaks") else { return };
    for t in tools.iter_mut() {
        if t.id != "gitleaks" || t.command != "gitleaks" {
            continue;
        }
        let old = t.args == strs(OLD_GITLEAKS_ARGS);
        if old {
            t.args = gl.args.clone();
        }
        if (old || t.args == gl.args) && t.timeout_secs == DEFAULT_TIMEOUT {
            t.timeout_secs = gl.timeout_secs;
        }
    }
}

/// The built-in presets (offered by default, editable like any other tool).
pub fn presets() -> Vec<ToolDef> {
    vec![
        ToolDef {
            id: "gitleaks".into(),
            name: "gitleaks".into(),
            command: "gitleaks".into(),
            // `--redact` hides the value even in the tool's own output; the parser never copies it anyway.
            // Files over 5 MB (game assets, archives, dumps) are skipped: reading them took minutes.
            args: strs(&[
                "dir", "{target}", "--no-banner", "--redact", "--exit-code", "0", "--report-format", "json", "--report-path", "-",
                "--log-level", "error", "--config", GITLEAKS_CONFIG_ARG, "--max-target-megabytes", "5",
            ]),
            format: Format::Gitleaks,
            scopes: vec![Scope::Files, Scope::Project, Scope::All],
            timeout_secs: GITLEAKS_TIMEOUT,
            auto_run: false,
        },
        ToolDef {
            id: "ruff".into(),
            name: "ruff".into(),
            command: "ruff".into(),
            args: strs(&["check", "--output-format", "json", "--exit-zero", "--no-cache", "{targets}"]),
            format: Format::Ruff,
            scopes: vec![Scope::Files, Scope::Project, Scope::All],
            timeout_secs: DEFAULT_TIMEOUT,
            auto_run: false,
        },
        ToolDef {
            id: "cargo-audit".into(),
            name: "cargo audit".into(),
            command: "cargo-audit".into(),
            args: strs(&["audit", "--json"]),
            format: Format::CargoAudit,
            scopes: vec![Scope::Project, Scope::All],
            timeout_secs: 300,
            auto_run: false,
        },
    ]
}

/// Drops unusable tools (no name or command), makes ids unique and non-empty, clamps the timeout.
pub fn sanitize_tools(tools: Vec<ToolDef>) -> Vec<ToolDef> {
    let mut out: Vec<ToolDef> = Vec::new();
    for mut t in tools {
        t.name = t.name.trim().to_string();
        t.command = t.command.trim().to_string();
        if t.name.is_empty() || t.command.is_empty() || t.command.contains('\0') {
            continue;
        }
        if t.scopes.is_empty() {
            t.scopes = vec![Scope::Project];
        }
        t.timeout_secs = t.timeout_secs.clamp(1, MAX_TIMEOUT);
        let mut id: String = t.id.trim().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c.to_ascii_lowercase() } else { '-' }).collect();
        if id.trim_matches('-').is_empty() {
            id = t.name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
        }
        let base = if id.trim_matches('-').is_empty() { "tool".to_string() } else { id };
        let mut unique = base.clone();
        let mut n = 2;
        while out.iter().any(|o| o.id == unique) {
            unique = format!("{base}-{n}");
            n += 1;
        }
        t.id = unique;
        out.push(t);
        if out.len() >= MAX_TOOLS {
            break;
        }
    }
    out
}

/// Outcome of importing a tool file: which ids were added or replaced, how many entries were unusable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPlan {
    pub tools: Vec<ToolDef>,
    pub added: Vec<String>,
    pub replaced: Vec<String>,
    pub skipped: usize,
}

/// Reads a tool file (a JSON array of tools, or `{"tools": [...]}`), sanitizes it and merges it into
/// `existing` by id: a known id is replaced in place, a new one is appended. Nothing is saved here.
pub fn plan_import(existing: &[ToolDef], json: &str) -> Result<ImportPlan, String> {
    let json = json.trim_start_matches('\u{feff}');
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("not valid JSON: {e}"))?;
    let list = match value {
        serde_json::Value::Array(a) => a,
        serde_json::Value::Object(mut o) => match o.remove("tools") {
            Some(serde_json::Value::Array(a)) => a,
            _ => return Err("expected a list of tools".into()),
        },
        _ => return Err("expected a list of tools".into()),
    };
    // Entries that do not even deserialize count as skipped, like unusable ones.
    let total = list.len();
    let parsed: Vec<ToolDef> = list.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
    let incoming = sanitize_tools(parsed);
    let skipped = total - incoming.len().min(total);
    let mut tools = existing.to_vec();
    let (mut added, mut replaced) = (Vec::new(), Vec::new());
    for t in incoming {
        if let Some(slot) = tools.iter_mut().find(|o| o.id == t.id) {
            replaced.push(t.id.clone());
            *slot = t;
        } else {
            added.push(t.id.clone());
            tools.push(t);
        }
    }
    let tools = sanitize_tools(tools);
    added.retain(|id| tools.iter().any(|t| &t.id == id));
    Ok(ImportPlan { tools, added, replaced, skipped })
}

/// False for a path that could be read as an option or that cannot be a path.
pub fn is_safe_arg_path(p: &str) -> bool {
    !p.is_empty() && !p.starts_with('-') && !p.contains('\0')
}

/// One argv list per process to start. Files that are not safe arguments are skipped.
pub fn build_runs(def: &ToolDef, scope: Scope, root: &Path, files: &[PathBuf]) -> Vec<Vec<String>> {
    let root_s = root.to_string_lossy().into_owned();
    let files: Vec<String> = files.iter().map(|f| f.to_string_lossy().into_owned()).filter(|f| is_safe_arg_path(f)).collect();
    let files_scope = scope == Scope::Files;
    if files_scope && files.is_empty() {
        return Vec::new();
    }
    let per_file = files_scope && def.args.iter().any(|a| a.contains("{target}"));
    let one = |target: Option<&str>| -> Vec<String> {
        let mut argv = Vec::new();
        for a in &def.args {
            if a == "{targets}" {
                if files_scope {
                    argv.extend(files.iter().cloned());
                } else {
                    argv.push(root_s.clone());
                }
            } else {
                argv.push(a.replace("{root}", &root_s).replace("{target}", target.unwrap_or(&root_s)));
            }
        }
        argv
    };
    if per_file {
        files.iter().take(MAX_EACH_FILES).map(|f| one(Some(f))).collect()
    } else {
        vec![one(None)]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    /// Absolute path.
    pub file: String,
    pub line: u32,
    pub rule: String,
    pub message: String,
}

fn absolute(root: &Path, file: &str) -> String {
    let p = Path::new(file);
    let full = if p.is_absolute() { p.to_path_buf() } else { root.join(p) };
    full.to_string_lossy().replace('/', "\\")
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn num(v: Option<&Value>) -> u32 {
    v.and_then(Value::as_u64).unwrap_or(0).min(u32::MAX as u64) as u32
}

/// Findings of one run's standard output. Secret values are never read: only rule, file and line.
pub fn parse_report(format: Format, stdout: &str, root: &Path) -> Result<Vec<Finding>, String> {
    if format == Format::Raw {
        return Ok(Vec::new());
    }
    let body = stdout.trim();
    if body.is_empty() {
        return Ok(Vec::new());
    }
    let v: Value = serde_json::from_str(body).map_err(|e| format!("unreadable report: {e}"))?;
    let mut out = Vec::new();
    match format {
        Format::Gitleaks => {
            for f in v.as_array().ok_or("unexpected gitleaks report")? {
                out.push(Finding {
                    file: absolute(root, &text(f, "File")),
                    line: num(f.get("StartLine")),
                    rule: text(f, "RuleID"),
                    message: text(f, "Description"),
                });
            }
        }
        Format::Ruff => {
            for f in v.as_array().ok_or("unexpected ruff report")? {
                out.push(Finding {
                    file: absolute(root, &text(f, "filename")),
                    line: num(f.get("location").and_then(|l| l.get("row"))),
                    rule: text(f, "code"),
                    message: text(f, "message"),
                });
            }
        }
        Format::CargoAudit => {
            let lock = absolute(root, "Cargo.lock");
            let mut push = |item: &Value| {
                let adv = item.get("advisory").filter(|a| !a.is_null());
                let pkg = item.get("package");
                let name = pkg.map(|p| format!("{} {}", text(p, "name"), text(p, "version"))).unwrap_or_default();
                let title = adv.map(|a| text(a, "title")).unwrap_or_default();
                out.push(Finding {
                    file: lock.clone(),
                    line: 1,
                    rule: adv.map(|a| text(a, "id")).filter(|s| !s.is_empty()).unwrap_or_else(|| "warning".into()),
                    message: format!("{name}: {title}").trim_matches([' ', ':']).to_string(),
                });
            };
            if let Some(list) = v.pointer("/vulnerabilities/list").and_then(Value::as_array) {
                list.iter().for_each(&mut push);
            }
            if let Some(w) = v.get("warnings").and_then(Value::as_object) {
                for items in w.values().filter_map(Value::as_array) {
                    items.iter().for_each(&mut push);
                }
            }
        }
        Format::Raw => {}
    }
    out.truncate(MAX_FINDINGS);
    Ok(out)
}

/// At most `MAX_RAW` bytes (cut on a character boundary) with a marker when cut.
pub fn truncate_raw(s: &str) -> String {
    if s.len() <= MAX_RAW {
        return s.to_string();
    }
    let mut end = MAX_RAW;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n…[truncated]", &s[..end])
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub id: String,
    pub tool_id: String,
    pub tool_name: String,
    pub scope: Scope,
    pub root: String,
    pub started_ms: i64,
    pub duration_ms: u64,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    /// Stopped by the user (not a failure). Missing in reports written before 0.2.1.
    #[serde(default)]
    pub stopped: bool,
    pub error: Option<String>,
    pub findings: Vec<Finding>,
    /// Output of a `raw` tool (and, on failure, the tool's error output); never of gitleaks.
    pub raw: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSummary {
    pub id: String,
    pub tool_id: String,
    pub tool_name: String,
    pub scope: Scope,
    pub root: String,
    pub started_ms: i64,
    pub findings: usize,
    pub failed: bool,
    pub timed_out: bool,
    pub stopped: bool,
    /// Absolute path of the report file (filled by `list_reports`).
    pub path: String,
}

impl Report {
    pub fn summary(&self) -> ReportSummary {
        ReportSummary {
            id: self.id.clone(),
            tool_id: self.tool_id.clone(),
            tool_name: self.tool_name.clone(),
            scope: self.scope,
            root: self.root.clone(),
            started_ms: self.started_ms,
            findings: self.findings.len(),
            failed: self.error.is_some() || self.timed_out,
            timed_out: self.timed_out,
            stopped: self.stopped,
            path: String::new(),
        }
    }
}

/// Report ids become file names: only `[A-Za-z0-9-]`.
pub fn report_id(started_ms: i64, tool_id: &str) -> String {
    let clean: String = tool_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
    format!("{started_ms}-{clean}")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub fn save_report(dir: &Path, r: &Report) -> io::Result<()> {
    if !valid_id(&r.id) {
        return Err(io::Error::other("invalid report id"));
    }
    std::fs::create_dir_all(dir)?;
    let text = serde_json::to_string_pretty(r).map_err(io::Error::other)?;
    let tmp = dir.join(format!("{}.json.tmp", r.id));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, dir.join(format!("{}.json", r.id)))?;
    let all = list_reports(dir);
    for old in all.iter().skip(KEEP_REPORTS) {
        let _ = std::fs::remove_file(dir.join(format!("{}.json", old.id)));
    }
    Ok(())
}

pub fn load_report(dir: &Path, id: &str) -> Option<Report> {
    if !valid_id(id) {
        return None;
    }
    let bytes = std::fs::read(dir.join(format!("{id}.json"))).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Deletes one report file and gives back what it held (`None`: no such report, nothing deleted).
pub fn delete_report(dir: &Path, id: &str) -> io::Result<Option<Report>> {
    let Some(r) = load_report(dir, id) else { return Ok(None) };
    std::fs::remove_file(dir.join(format!("{id}.json")))?;
    Ok(Some(r))
}

/// Deletes every report file (only `<id>.json` files with a valid id; anything else is left). Gives the count.
pub fn clear_reports(dir: &Path) -> io::Result<usize> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(0) };
    let mut n = 0;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".json") else { continue };
        if valid_id(id) && e.path().is_file() {
            std::fs::remove_file(e.path())?;
            n += 1;
        }
    }
    Ok(n)
}

/// Newest first.
pub fn list_reports(dir: &Path) -> Vec<ReportSummary> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<ReportSummary> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".json")?.to_string();
            let mut s = load_report(dir, &id)?.summary();
            s.path = std::path::absolute(dir.join(&name)).unwrap_or_else(|_| dir.join(&name)).to_string_lossy().into_owned();
            Some(s)
        })
        .collect();
    out.sort_by(|a, b| b.started_ms.cmp(&a.started_ms).then_with(|| b.id.cmp(&a.id)));
    out
}

/// Drops ANSI escape sequences (`ESC [ ... letter`, and lone escapes).
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        if chars.peek() == Some(&'[') {
            chars.next();
            for n in chars.by_ref() {
                if ('@'..='~').contains(&n) {
                    break;
                }
            }
        }
    }
    out
}

/// The file named by a gitleaks trace line `TRC scanning path path="ui\\column.js"` (colours allowed),
/// unescaped. Any other line gives `None`: nothing else of gitleaks' error output is ever kept.
pub fn gitleaks_scanned_path(line: &str) -> Option<String> {
    let clean = strip_ansi(line);
    let at = clean.find("TRC scanning path ")?;
    let rest = &clean[at + "TRC scanning path ".len()..];
    let q = rest.find("path=\"")?;
    let mut out = String::new();
    let mut chars = rest[q + "path=\"".len()..].chars();
    loop {
        match chars.next()? {
            '"' => break,
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    (!out.is_empty()).then_some(out)
}
