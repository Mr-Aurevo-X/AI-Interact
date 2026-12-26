//! DTOs sent to the webview and the Tauri commands.

use crate::live::{now_ms, stable_hook_exe, Core, Emit, Live};
use memcore_core::events::{is_md_path, is_memory_path, norm_path, MemEvent, MemEventKind};
use memcore_core::graph::{build_graph, EdgeTarget};
use memcore_core::health::{HealthKind, HealthReport};
use memcore_core::hooks::{self, HookState};
use memcore_core::memory::{MemType, Memory};
use memcore_core::projtree::{self, ProjectTree};
use memcore_core::stats::{glow, size_factor, Stat};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;

// ---------------------------------------------------------------- DTOs

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeDto {
    pub id: String,
    pub project: String,
    pub name: String,
    pub description: String,
    pub mtype: String,
    pub color_key: String,
    pub is_index: bool,
    pub ghost: Option<String>,
    pub size: f32,
    pub glow: f32,
    pub recalls: u32,
    pub writes: u32,
    pub last_activity: Option<i64>,
    pub last_recall: Option<i64>,
    /// Last change of the file.
    pub modified_ms: Option<i64>,
    pub bytes: usize,
    /// Ids of the memories an `ambiguous` ghost could mean; empty otherwise.
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct EdgeDto {
    pub from: String,
    pub to: String,
}

/// A project folder (`~/.claude/projects/<slug>`, with sessions or memories), in folder-tree order.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDto {
    pub slug: String,
    pub label: String,
    /// Memories (index files excluded).
    pub count: usize,
    /// Its real folder (the merged folder when several were merged).
    pub path: String,
    pub sessions: usize,
    pub last_session: Option<i64>,
    /// Merged slugs (git worktrees, deeper folders, temporary session folders): their memories carry `slug`.
    pub aliases: Vec<String>,
    /// Index of its node in `GraphDto::folders`.
    pub node: usize,
    /// Recalls and writes of its memories in the last 30 days.
    pub usage: u32,
    /// Its folder is gone from disk (kept because it has memories): shown dimmed.
    pub missing: bool,
}

/// A node of the folder tree (`GraphDto::folders`, depth-first): `parent` -1 for a top-level node (the main root,
/// "Outside <root>", "Sessions without folder"); `project` = the slug of the project it holds, if any.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderDto {
    pub label: String,
    pub path: String,
    pub parent: i64,
    pub depth: usize,
    pub project: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphDto {
    pub nodes: Vec<NodeDto>,
    pub edges: Vec<EdgeDto>,
    pub projects: Vec<ProjectDto>,
    pub claude_md: Vec<String>,
    pub sessions: Vec<String>,
    /// Project slugs in vertebra order: the folder tree, depth-first.
    pub spine: Vec<String>,
    /// The folder tree of the projects.
    pub folders: Vec<FolderDto>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TreeNodeDto {
    /// Path relative to the code root, '/'-separated; "" = the root.
    pub id: String,
    pub is_dir: bool,
}

/// `get_tree` and `mem://tree`. `nodes` is empty until the first scan (or when the root is refused).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TreeDto {
    pub root: String,
    pub nodes: Vec<TreeNodeDto>,
}

/// `mem://tree-diff`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TreeDiffDto {
    pub added: Vec<TreeNodeDto>,
    pub removed: Vec<String>,
}

/// `mem://code`: one brain event (phase `pre`). `id` is the tree node (or its nearest kept
/// ancestor), `None` without a file or outside the code root.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CodeEventDto {
    /// Opaque call identity for in-memory deduplication, independent of the tree node.
    pub tool_use_id: Option<String>,
    pub id: Option<String>,
    /// `read`, `write`, `bash` or `think`.
    pub kind: String,
    pub session: Option<String>,
    /// Tool name as the brain sent it (`Read`, `Bash`…), for the live action stream.
    #[serde(default)]
    pub tool: Option<String>,
    /// File as the brain sent it (absolute path), for the live action stream.
    #[serde(default)]
    pub file: Option<String>,
    /// Short action description. Shell commands never carry detail.
    #[serde(default)]
    pub detail: Option<String>,
    /// Slug of the project the file belongs to (the deepest project folder holding it), when known.
    #[serde(default)]
    pub project: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryDto {
    pub node: NodeDto,
    pub body: String,
    pub modified: Option<String>,
    pub origin_session: Option<String>,
    pub recalls: u32,
    pub writes: u32,
    pub last_recall: Option<i64>,
    pub last_write: Option<i64>,
    pub sessions: Vec<String>,
    pub links_out: Vec<String>,
    pub links_in: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthItemDto {
    /// `notRecalled`, `brokenLink`, `orphan`, `notInIndex`, `duplicate` or `missingPath`.
    pub kind: String,
    /// Node id of the memory, as in `NodeDto.id`.
    pub id: String,
    pub name: String,
    pub project: String,
    pub detail: String,
    /// Node id of the other memory (duplicates).
    pub other: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthDto {
    pub items: Vec<HealthItemDto>,
    pub coverage_days: u32,
    pub not_recalled_active: bool,
    /// Items per kind; every kind is present (0 when none).
    pub counts: HashMap<String, u32>,
}

/// Where the hooks buttons write, shown in the confirmation before acting.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HooksInfoDto {
    /// `absent`, `installed` or `stale` (entries present but out of date: "Repair hooks").
    pub state: HookState,
    pub settings: String,
    pub backups: String,
}

/// Position and size of the compact window, in physical pixels.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// `default` on the struct: every missing field takes its default, so older files load.
/// Result of reading a tool file: the merged list, what changed, and the saved settings when applied.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportDto {
    pub tools: Vec<memcore_core::tools::ToolDef>,
    pub added: Vec<String>,
    pub replaced: Vec<String>,
    pub skipped: usize,
    pub settings: Option<SettingsDto>,
}

/// Unknown keys (e.g. the old `compactFilter`, never written by any UI) are ignored.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsDto {
    /// Project slugs hidden in compact mode; empty = everything shown.
    pub hidden_projects: Vec<String>,
    pub nicknames: HashMap<String, String>,
    pub compact_bounds: Option<Bounds>,
    pub click_through: bool,
    pub shortcut: String,
    pub autostart: bool,
    /// Roots of the code tree shown in the overview; empty = no code tree.
    pub code_roots: Vec<String>,
    /// Mascot at the base of the brain: a file path or `builtin:<name>`; `None` = nothing drawn.
    pub mascot: Option<String>,
    /// Old single-root key: read for migration only, never written.
    #[serde(skip_serializing)]
    pub code_root: Option<String>,
    /// Face used for a folder with no entry in `faces`.
    pub default_face: String,
    /// Face per project folder: key = `face_key(folder)`, value one of `FACE_KEYS`.
    pub faces: HashMap<String, String>,
    /// Corner window mode: `"faces"` or `"brain"`.
    pub corner_mode: String,
    /// Shortcut that switches the corner mode.
    pub faces_shortcut: String,
    /// Faces board position per project folder (key = `face_key(folder)`), fractions of the board.
    pub face_tiles: BTreeMap<String, TilePos>,
    /// Look of the 3D overview: `"neural"` (glowing fibers), `"strings"` (string theory), `"atom"` or `"tokamak"`
    /// (fusion reactor).
    pub visual_style: String,
    /// Context window used for the context gauge: `"auto"` (model table or learned), `"200k"` or `"1m"`.
    pub context_limit: String,
    /// Context limit learned per model id (lowercase) from Claude Code's auto-compactions.
    pub context_learned: BTreeMap<String, u64>,
    /// Desktop notification when a session starts waiting for the user and no window has focus.
    pub notify_on_wait: bool,
    /// Desktop notification when the context of a session is nearly full (off by default).
    pub notify_on_context: bool,
    /// Which risky things are told ("Careful!", `memcore_core::danger`).
    pub danger_alerts: memcore_core::danger::DangerAlerts,
    /// External tools the user runs from the Tools page (declared here only, never read from a project).
    pub tools: Vec<memcore_core::tools::ToolDef>,
    /// "Where was I?": keep a short record of each session when a turn ends.
    pub resume_memory: bool,
}

/// Position of a face tile on the Faces board, as fractions (0..1) of the board size.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct TilePos {
    pub x: f64,
    pub y: f64,
}

impl TilePos {
    /// `None` when a value is not finite; otherwise both values clamped to 0..=1.
    fn clamped(self) -> Option<TilePos> {
        (self.x.is_finite() && self.y.is_finite()).then(|| TilePos { x: self.x.clamp(0.0, 1.0), y: self.y.clamp(0.0, 1.0) })
    }
}

/// Valid face names.
pub const FACE_KEYS: [&str; 6] = ["blob", "robot", "ghost", "cat", "sphere", "minimal"];
/// Valid corner modes.
pub const CORNER_MODES: [&str; 2] = ["faces", "brain"];
/// Valid overview styles.
pub const VISUAL_STYLES: [&str; 4] = ["neural", "strings", "atom", "tokamak"];

/// Current name of a saved overview style: the three styles replaced in 17.21 lead to the one that took their place.
fn style_name(saved: &str) -> &str {
    match saved {
        "circuit" => "strings",
        "helix" => "atom",
        "swarm" => "tokamak",
        other if VISUAL_STYLES.contains(&other) => other,
        _ => "neural",
    }
}
/// Valid context limit settings.
pub const CONTEXT_LIMITS: [&str; 3] = ["auto", "200k", "1m"];

/// Key of a project folder in `SettingsDto::faces`: forward slashes, lowercase, no trailing `/`.
pub fn face_key(folder: &str) -> String {
    memcore_core::events::norm_path(folder).trim_end_matches('/').to_string()
}

impl Default for SettingsDto {
    fn default() -> Self {
        SettingsDto {
            hidden_projects: Vec::new(),
            nicknames: HashMap::new(),
            compact_bounds: None,
            click_through: false,
            shortcut: "Ctrl+Alt+I".into(),
            autostart: false,
            code_roots: Vec::new(),
            mascot: None,
            code_root: None,
            default_face: "blob".into(),
            faces: HashMap::new(),
            corner_mode: "faces".into(),
            faces_shortcut: "Ctrl+Alt+F".into(),
            face_tiles: BTreeMap::new(),
            visual_style: "neural".into(),
            context_limit: "auto".into(),
            notify_on_wait: false,
            notify_on_context: false,
            danger_alerts: Default::default(),
            context_learned: BTreeMap::new(),
            tools: memcore_core::tools::presets(),
            resume_memory: true,
        }
    }
}

impl SettingsDto {
    /// What decides the context limit of the gauge (`ctxwatch`).
    pub fn limit_policy(&self) -> memcore_core::context::LimitPolicy {
        use memcore_core::context::{LimitPolicy, DEFAULT_LIMIT, LARGE_LIMIT};
        let setting = match self.context_limit.as_str() {
            "200k" => Some(DEFAULT_LIMIT),
            "1m" => Some(LARGE_LIMIT),
            _ => None,
        };
        LimitPolicy { setting, learned: self.context_learned.clone() }
    }

    fn file(data: &Path) -> PathBuf {
        data.join("settings.json")
    }

    /// Missing or unreadable file -> defaults. An invalid file is first renamed
    /// `settings.json.invalid-<ms>` so that the next save never overwrites it silently.
    pub fn load(data: &Path) -> SettingsDto {
        let file = Self::file(data);
        let Ok(bytes) = std::fs::read(&file) else { return SettingsDto::default() };
        let parsed = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|t| serde_json::from_str::<SettingsDto>(t.trim_start_matches('\u{feff}')).ok());
        if let Some(mut s) = parsed {
            if let Some(old) = s.code_root.take() {
                if s.code_roots.is_empty() && !old.trim().is_empty() {
                    s.code_roots = vec![old];
                }
            }
            if !CORNER_MODES.contains(&s.corner_mode.as_str()) {
                s.corner_mode = "faces".into();
            }
            if !CONTEXT_LIMITS.contains(&s.context_limit.as_str()) {
                s.context_limit = "auto".into();
            }
            s.context_learned.retain(|k, v| !k.trim().is_empty() && *v > 0);
            s.visual_style = style_name(&s.visual_style).into();
            s.tools = memcore_core::tools::sanitize_tools(std::mem::take(&mut s.tools));
            memcore_core::tools::upgrade_presets(&mut s.tools);
            s.face_tiles = std::mem::take(&mut s.face_tiles)
                .into_iter()
                .filter_map(|(k, p)| p.clamped().map(|p| (k, p)))
                .collect();
            return s;
        }
        let aside = data.join(format!("settings.json.invalid-{}", now_ms()));
        match std::fs::rename(&file, &aside) {
            Ok(()) => crate::live::log(&format!("invalid settings set aside: {}", aside.display())),
            Err(e) => crate::live::log(&format!("invalid settings not set aside: {e}")),
        }
        SettingsDto::default()
    }

    pub fn save(&self, data: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data)?;
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = data.join("settings.json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, Self::file(data))
    }
}

/// First launch only: copies a few settings from an installed Memory Core. The source is only
/// read (parsed directly, never renamed). Returns true when a file was imported.
pub fn import_memory_core(from_data: &Path, to_data: &Path) -> bool {
    let to_file = SettingsDto::file(to_data);
    if to_file.exists() {
        return false;
    }
    let Ok(bytes) = std::fs::read(SettingsDto::file(from_data)) else { return false };
    let Some(src) = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|t| serde_json::from_str::<SettingsDto>(t.trim_start_matches('\u{feff}')).ok())
    else {
        return false;
    };
    let mut next = SettingsDto::default();
    next.hidden_projects = src.hidden_projects;
    next.nicknames = src.nicknames;
    next.compact_bounds = src.compact_bounds;
    next.mascot = src.mascot;
    next.code_roots = src.code_roots;
    if let Some(old) = src.code_root {
        if next.code_roots.is_empty() && !old.trim().is_empty() {
            next.code_roots = vec![old];
        }
    }
    if next.save(to_data).is_err() {
        return false;
    }
    crate::live::log("settings imported from Memory Core");
    true
}

/// Changes the settings in memory and on disk (`<data>/settings.json`).
pub fn update_settings(live: &Live, change: impl FnOnce(&mut SettingsDto)) -> Result<SettingsDto, String> {
    let mut core = live.lock();
    let mut next = core.settings.clone();
    change(&mut next);
    next.save(&core.paths.data).map_err(|e| format!("settings not saved: {e}"))?;
    core.settings = next.clone();
    Ok(next)
}

/// Result of a code-roots change: the roots kept and why the others were dropped.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RootsDto {
    pub roots: Vec<String>,
    pub notices: Vec<String>,
}

/// Settings changes shared by the Tauri commands and the web layer. Each one saves, then reloads.
pub mod api {
    use super::*;

    pub fn get_settings(live: &Live) -> SettingsDto {
        live.lock().settings.clone()
    }

    /// Projects hidden in compact mode (only this field changes).
    pub fn set_hidden_projects(live: &Live, slugs: Vec<String>) -> Result<(), String> {
        let mut slugs = slugs;
        slugs.sort();
        slugs.dedup();
        update_settings(live, |s| s.hidden_projects = slugs)?;
        live.reload_settings();
        Ok(())
    }

    /// Roots of the code tree: normalized (see `normalize_roots`), the new ones checked for real
    /// (`vet_roots`: existing folder on a local drive), saved, applied at once.
    pub fn set_code_roots(live: &Live, roots: Vec<String>) -> Result<RootsDto, String> {
        let (kept, mut notices) = crate::code::normalize_roots(&roots);
        let saved = live.lock().settings.code_roots.clone();
        let (kept, vet_notices) = crate::code::vet_roots(kept, &saved, crate::live::drive_is_local);
        notices.extend(vet_notices);
        let kept: Vec<String> = kept.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        update_settings(live, |s| s.code_roots = kept.clone())?;
        live.reload_settings();
        Ok(RootsDto { roots: kept, notices })
    }

    /// Mascot: `None` or empty = nothing drawn; else `builtin:<name>` or a file path, checked before saving.
    pub fn set_mascot(live: &Live, value: Option<String>) -> Result<(), String> {
        let value = value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        if let Some(v) = &value {
            crate::mascot::load_mascot(v, &crate::mascot::ui_dir())?;
        }
        update_settings(live, |s| s.mascot = value.clone())?;
        live.reload_settings();
        Ok(())
    }

    /// Face for one project folder (`None` = back to the default face). Unknown face: refused.
    pub fn set_face(live: &Live, folder: &str, face: Option<String>) -> Result<SettingsDto, String> {
        if let Some(f) = &face {
            if !FACE_KEYS.contains(&f.as_str()) {
                return Err(format!("unknown face: {f}"));
            }
        }
        let key = face_key(folder);
        let out = update_settings(live, |s| match &face {
            Some(f) => {
                s.faces.insert(key.clone(), f.clone());
            }
            None => {
                s.faces.remove(&key);
            }
        })?;
        live.reload_settings();
        Ok(out)
    }

    /// Faces board position of one project folder (`None` = back to the grid). Fractions are clamped to 0..1.
    pub fn set_face_tile(live: &Live, folder: &str, pos: Option<TilePos>) -> Result<SettingsDto, String> {
        let key = face_key(folder);
        if key.is_empty() {
            return Err("no folder".into());
        }
        let pos = match pos {
            Some(p) => Some(p.clamped().ok_or("invalid tile position")?),
            None => None,
        };
        let out = update_settings(live, |s| match pos {
            Some(p) => {
                s.face_tiles.insert(key.clone(), p);
            }
            None => {
                s.face_tiles.remove(&key);
            }
        })?;
        live.reload_settings();
        Ok(out)
    }

    /// Forgets every saved tile position ("Arrange").
    pub fn clear_face_tiles(live: &Live) -> Result<SettingsDto, String> {
        let out = update_settings(live, |s| s.face_tiles.clear())?;
        live.reload_settings();
        Ok(out)
    }

    /// Face for folders without their own entry. Unknown face: refused.
    pub fn set_default_face(live: &Live, face: String) -> Result<SettingsDto, String> {
        if !FACE_KEYS.contains(&face.as_str()) {
            return Err(format!("unknown face: {face}"));
        }
        let out = update_settings(live, |s| s.default_face = face.clone())?;
        live.reload_settings();
        Ok(out)
    }

    /// Corner window mode, `faces` or `brain`. Anything else: refused.
    pub fn set_corner_mode(live: &Live, mode: String) -> Result<SettingsDto, String> {
        if !CORNER_MODES.contains(&mode.as_str()) {
            return Err(format!("unknown corner mode: {mode}"));
        }
        let out = update_settings(live, |s| s.corner_mode = mode.clone())?;
        live.reload_settings();
        Ok(out)
    }

    /// Replaces the declared tools (sanitized: names, commands, timeouts, unique ids).
    pub fn set_tools(live: &Live, tools: Vec<memcore_core::tools::ToolDef>) -> Result<SettingsDto, String> {
        let tools = memcore_core::tools::sanitize_tools(tools);
        let out = update_settings(live, |s| s.tools = tools.clone())?;
        live.reload_settings();
        Ok(out)
    }

    /// Reads a tool file (see `plan_import`). With `apply` false nothing is saved: the UI shows the list and
    /// asks first. With `apply` true the merged list is sanitized and saved like `set_tools`.
    pub fn import_tools(live: &Live, json: String, apply: bool) -> Result<ImportDto, String> {
        let current = live.lock().settings.tools.clone();
        let plan = memcore_core::tools::plan_import(&current, &json)?;
        let settings = if apply {
            let tools = plan.tools.clone();
            let out = update_settings(live, |s| s.tools = tools.clone())?;
            live.reload_settings();
            Some(out)
        } else {
            None
        };
        Ok(ImportDto { tools: plan.tools, added: plan.added, replaced: plan.replaced, skipped: plan.skipped, settings })
    }

    /// Overview style, `neural`, `strings`, `atom` or `tokamak`. Anything else: refused.
    pub fn set_visual_style(live: &Live, style: String) -> Result<SettingsDto, String> {
        if !VISUAL_STYLES.contains(&style.as_str()) {
            return Err(format!("unknown visual style: {style}"));
        }
        let out = update_settings(live, |s| s.visual_style = style.clone())?;
        live.reload_settings();
        Ok(out)
    }

    /// Context limit of the gauge: `"auto"`, `"200k"` or `"1m"`.
    pub fn set_context_limit(live: &Live, limit: String) -> Result<SettingsDto, String> {
        if !CONTEXT_LIMITS.contains(&limit.as_str()) {
            return Err(format!("unknown context limit: {limit}"));
        }
        let out = update_settings(live, |s| s.context_limit = limit.clone())?;
        live.reload_settings();
        Ok(out)
    }

    /// Notify when a session starts waiting (off by default).
    pub fn set_notify_on_wait(live: &Live, on: bool) -> Result<SettingsDto, String> {
        update_settings(live, |s| s.notify_on_wait = on)
    }

    /// Notify when the context of a session is nearly full (off by default).
    pub fn set_notify_on_context(live: &Live, on: bool) -> Result<SettingsDto, String> {
        update_settings(live, |s| s.notify_on_context = on)
    }

    /// Turns one kind of "Careful!" alert on or off: `"wideDelete"`, `"delete"`, `"push"`, `"outside"` or `"aiSettings"`.
    pub fn set_danger_alert(live: &Live, kind: String, on: bool) -> Result<SettingsDto, String> {
        if !memcore_core::danger::DangerAlerts::default().set(&kind, on) {
            return Err(format!("unknown alert kind: {kind}"));
        }
        let out = update_settings(live, |s| {
            s.danger_alerts.set(&kind, on);
        })?;
        live.refresh_faces();
        Ok(out)
    }

    /// The user has seen the alerts of a session up to `upto`.
    pub fn seen_danger(live: &Live, id: String, upto: u64) -> Result<(), String> {
        live.see_danger(&id, upto);
        Ok(())
    }

    /// Opens the project folder of a live session; the folder comes from the live faces, never from the caller.
    pub fn open_session_folder(live: &Live, id: &str, open: impl FnOnce(&str) -> Result<(), String>) -> Result<(), String> {
        let folder = crate::control::folder_of(&live.faces(), id)?;
        open(&folder)
    }

    /// The mascot to draw; an unreadable one is an error (the map keeps working without it).
    pub fn get_mascot(live: &Live) -> Result<Option<crate::mascot::MascotDto>, String> {
        let value = live.lock().settings.mascot.clone();
        match value {
            None => Ok(None),
            Some(v) => crate::mascot::load_mascot(&v, &crate::mascot::ui_dir()).map(Some),
        }
    }

    /// Names of the bundled mascots, for the Settings picker.
    pub fn list_mascots() -> Vec<String> {
        crate::mascot::list_builtin(&crate::mascot::ui_dir())
    }

    pub fn get_memory(live: &Live, path: &str) -> Result<MemoryDto, String> {
        memory_dto(&live.lock(), path, now_ms()).ok_or_else(|| "memory not found".into())
    }

    pub fn hooks_status(live: &Live) -> Result<HookState, String> {
        let paths = live.lock().paths.clone();
        let stable = stable_hook_exe(&paths.data);
        let state = hooks::hooks_status(&paths.settings, &stable).map_err(|e| e.to_string())?;
        Ok(if state == HookState::Installed && relay_differs(&paths.hook_exe, &stable) { HookState::Stale } else { state })
    }

    /// The relay shipped with this app is not the one the hooks run: the app was rebuilt since. False without a
    /// shipped relay, which a repair would need.
    fn relay_differs(shipped: &Path, stable: &Path) -> bool {
        std::fs::read(shipped).is_ok_and(|new| std::fs::read(stable).map_or(true, |old| old != new))
    }

    pub fn hooks_info(live: &Live) -> Result<HooksInfoDto, String> {
        let paths = live.lock().paths.clone();
        Ok(HooksInfoDto {
            state: hooks_status(live)?,
            settings: id_of(&paths.settings),
            backups: id_of(&paths.backups()),
        })
    }

    /// Copies the relay to `dst`: nothing when the bytes are already identical, else through a
    /// `.tmp` in the same folder renamed over the target (a failed rename removes the `.tmp`).
    fn copy_relay(src: &Path, dst: &Path) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("cannot copy the hook relay to {}: {e}", dst.display());
        let new = std::fs::read(src).map_err(fail)?;
        if std::fs::read(dst).is_ok_and(|old| old == new) {
            return Ok(());
        }
        let mut tmp = dst.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, &new).map_err(fail)?;
        std::fs::rename(&tmp, dst).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            fail(e)
        })
    }

    /// Installs or repairs. Returns the backup path, or `None` when nothing had to be written.
    pub fn hooks_install(live: &Live) -> Result<Option<String>, String> {
        let paths = live.lock().paths.clone();
        if !paths.hook_exe.is_file() {
            return Err(format!("hook relay not found: {}", paths.hook_exe.display()));
        }
        let stable = stable_hook_exe(&paths.data);
        if let Some(dir) = stable.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        copy_relay(&paths.hook_exe, &stable)?;
        hooks::install_hooks(&paths.settings, &stable, &paths.backups())
            .map(|b| b.as_deref().map(id_of))
            .map_err(|e| e.to_string())
    }

    /// Returns the backup path, or `None` when nothing had to be written.
    pub fn hooks_uninstall(live: &Live) -> Result<Option<String>, String> {
        let paths = live.lock().paths.clone();
        hooks::uninstall_hooks(&paths.settings, &paths.backups())
            .map(|b| b.as_deref().map(id_of))
            .map_err(|e| e.to_string())
    }

    /// Blocking: scans every body.
    pub fn search(live: &Live, query: &str) -> Vec<String> {
        search_ids(&live.lock(), query)
    }

    /// Opens a memory or a known `CLAUDE.md` with `open`; any other path is refused.
    pub fn open_in_editor(live: &Live, path: &str, open: impl FnOnce(&str) -> Result<(), String>) -> Result<(), String> {
        let allowed = {
            let core = live.lock();
            may_open(path, &core.paths.projects, &claude_md_list(&core))
        };
        if !allowed {
            return Err("open refused: not a memory nor a CLAUDE.md".into());
        }
        open(path)
    }
}

// ---------------------------------------------------------------- graph building

fn type_keys(t: MemType) -> (&'static str, &'static str) {
    match t {
        MemType::User => ("user", "green"),
        MemType::Feedback => ("feedback", "orange"),
        MemType::Project => ("project", "cyan"),
        MemType::Reference => ("reference", "violet"),
        MemType::Unknown => ("unknown", "grey"),
    }
}

fn id_of(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn node_dto(m: &Memory, stat: Option<&Stat>, mtime: Option<i64>, bytes: usize, now: i64) -> NodeDto {
    let (mtype, color) = type_keys(m.mtype);
    let st = stat.cloned().unwrap_or_default();
    let last_activity = [st.last_recall, st.last_write, mtime].into_iter().flatten().max();
    NodeDto {
        id: id_of(&m.path),
        project: m.project.clone(),
        name: m.name.clone(),
        description: m.description.clone(),
        mtype: mtype.into(),
        color_key: color.into(),
        is_index: m.is_index,
        ghost: None,
        size: size_factor(st.recalls),
        glow: glow(last_activity, now),
        recalls: st.recalls,
        writes: st.writes,
        last_activity,
        last_recall: st.last_recall,
        modified_ms: mtime,
        bytes,
        candidates: Vec::new(),
    }
}

fn ghost_dto(project: &str, wanted: &str, kind: &str, candidates: Vec<String>) -> NodeDto {
    NodeDto {
        id: format!("ghost:{project}:{wanted}"),
        project: project.into(),
        name: wanted.into(),
        description: String::new(),
        mtype: "unknown".into(),
        color_key: "grey".into(),
        is_index: false,
        ghost: Some(kind.into()),
        size: 1.0,
        glow: 0.3,
        recalls: 0,
        writes: 0,
        last_activity: None,
        last_recall: None,
        modified_ms: None,
        bytes: 0,
        candidates,
    }
}

/// Absolute path on a local drive (`C:\…` or `\\?\C:\…`), checked lexically: no
/// filesystem access, so a UNC/device path never triggers a network (SMB) lookup.
pub fn is_local_disk_path(p: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        let mut comps = p.components();
        let disk = matches!(
            comps.next(),
            Some(Component::Prefix(pre)) if matches!(pre.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        );
        disk && matches!(comps.next(), Some(Component::RootDir))
    }
    #[cfg(not(windows))]
    {
        p.is_absolute()
    }
}

/// `~/.claude/CLAUDE.md` when it exists, then every distinct local `CLAUDE.md` seen loading.
/// Journal paths that are not local-disk absolute paths are dropped and never touched.
pub fn claude_md_list(core: &Core) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let home = core.paths.home_claude_md().filter(|p| is_local_disk_path(p) && p.is_file());
    let loaded = core
        .journal
        .events()
        .iter()
        .filter(|e| e.kind == MemEventKind::ClaudeMdLoad)
        .filter_map(|e| e.path.clone())
        .filter(|p| is_local_disk_path(p));
    for p in home.into_iter().chain(loaded) {
        let s = id_of(&p);
        if seen.insert(norm_path(&s)) {
            out.push(s);
        }
    }
    out
}

/// Adds a ghost once (same project + name = same ghost) and returns its id.
fn push_ghost(nodes: &mut Vec<NodeDto>, seen: &mut BTreeSet<String>, ghost: NodeDto) -> String {
    let id = ghost.id.clone();
    if seen.insert(id.clone()) {
        nodes.push(ghost);
    }
    id
}

pub fn graph_dto(core: &Core, now: i64) -> GraphDto {
    let g = build_graph(core.cache.memories());
    let stats = core.journal.aggregate();
    let mut nodes: Vec<NodeDto> = g
        .nodes
        .iter()
        .map(|m| {
            let id = id_of(&m.path);
            let cached = core.cache.get(&id);
            let bytes = cached.map_or(0, |c| c.bytes());
            node_dto(m, stats.get(&norm_path(&id)), cached.and_then(|c| c.mtime_ms), bytes, now)
        })
        .collect();
    let project_of: HashMap<String, String> =
        g.nodes.iter().map(|m| (norm_path(&id_of(&m.path)), m.project.clone())).collect();

    let mut ghosts = BTreeSet::new();
    let mut seen_edges = BTreeSet::new();
    let mut edges = Vec::new();
    for e in &g.edges {
        let from = id_of(&e.from);
        let project = project_of.get(&norm_path(&from)).cloned().unwrap_or_default();
        let to = match &e.to {
            EdgeTarget::Node(p) => id_of(p),
            EdgeTarget::Missing(w) => push_ghost(&mut nodes, &mut ghosts, ghost_dto(&project, w, "missing", Vec::new())),
            EdgeTarget::Ambiguous(w, cands) => {
                let ids = cands.iter().map(|p| id_of(p)).collect();
                push_ghost(&mut nodes, &mut ghosts, ghost_dto(&project, w, "ambiguous", ids))
            }
        };
        let edge = EdgeDto { from, to };
        if seen_edges.insert(edge.clone()) {
            edges.push(edge);
        }
    }

    let counts: HashMap<String, usize> = g.projects
        .iter()
        .map(|slug| (slug.clone(), g.nodes.iter().filter(|m| &m.project == slug && !m.is_index).count()))
        .collect();
    let tree = project_tree(core, &counts, now);
    // the memories of a merged folder belong to the project that holds it
    let owner: HashMap<String, String> = tree
        .projects
        .iter()
        .flat_map(|p| p.aliases.iter().map(move |a| (a.to_lowercase(), p.slug.clone())))
        .collect();
    for n in &mut nodes {
        if let Some(o) = owner.get(&n.project.to_lowercase()) {
            n.project = o.clone();
        }
    }
    let labels = tree.labels(&core.settings.nicknames);
    {
        let mut known = core.project_labels.lock().unwrap_or_else(|p| p.into_inner());
        known.clear();
        for (p, l) in tree.projects.iter().zip(&labels) {
            for s in std::iter::once(&p.slug).chain(&p.aliases) {
                known.insert(s.to_lowercase(), l.clone());
            }
        }
    }
    let all_slugs: Vec<String> = tree.projects.iter().flat_map(|p| std::iter::once(p.slug.clone()).chain(p.aliases.iter().cloned())).collect();
    let usage = project_usage(core, &all_slugs, now);
    let projects: Vec<ProjectDto> = tree
        .projects
        .iter()
        .zip(labels)
        .map(|(p, label)| ProjectDto {
            slug: p.slug.clone(),
            label,
            count: p.memories,
            path: p.folder.clone(),
            sessions: p.sessions,
            last_session: p.last_session_ms,
            aliases: p.aliases.clone(),
            node: p.node,
            usage: std::iter::once(&p.slug).chain(&p.aliases).map(|s| usage.get(s).copied().unwrap_or(0)).sum(),
            missing: p.missing,
        })
        .collect();
    let folders = tree
        .nodes
        .iter()
        .map(|n| FolderDto {
            label: n.label.clone(),
            path: n.path.clone(),
            parent: n.parent.map_or(-1, |p| p as i64),
            depth: n.depth,
            project: n.project.map(|p| tree.projects[p].slug.clone()),
        })
        .collect();
    let spine = tree.projects.iter().map(|p| p.slug.clone()).collect();
    GraphDto { nodes, edges, projects, claude_md: claude_md_list(core), sessions: core.sessions.active(now), spine, folders }
}

/// How long a folder tree is reused when the memory counts did not change (session counts may lag that long).
const TREE_TTL_MS: i64 = 10_000;

/// The folder tree of the projects (`projtree`): rebuilt when the memory counts change or after `TREE_TTL_MS`;
/// the real folder of each slug is looked up once (transcript head, else the folders on disk).
/// Project of a file, from the last folder tree (no disk access): the deepest project folder holding it.
pub fn project_of_file(core: &Core, file: &str) -> Option<String> {
    let cache = core.folders.lock().unwrap_or_else(|p| p.into_inner());
    cache.tree.as_ref().and_then(|(_, _, t)| t.route_file(file)).map(|p| p.slug.clone())
}

pub fn project_tree(core: &Core, counts: &HashMap<String, usize>, now: i64) -> ProjectTree {
    let mut cache = core.folders.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((at, c, t)) = &cache.tree {
        if c == counts && (0..TREE_TTL_MS).contains(&(now - at)) {
            return t.clone();
        }
    }
    let scanned = projtree::scan(&core.paths.projects, counts, &mut cache.real);
    let tree = projtree::build_tree(&scanned);
    cache.tree = Some((now, counts.clone(), tree.clone()));
    tree
}

/// Recalls + writes of the last 30 days per project slug (keys as in `projects`), from the journal.
pub fn project_usage(core: &Core, projects: &[String], now: i64) -> HashMap<String, u32> {
    let by_lower: HashMap<String, &String> = projects.iter().map(|p| (p.to_lowercase(), p)).collect();
    let since = now - USAGE_WINDOW_MS;
    let mut usage: HashMap<String, u32> = HashMap::new();
    for e in core.journal.events() {
        if e.ts_ms < since || !matches!(e.kind, MemEventKind::Recall | MemEventKind::Write | MemEventKind::Create) {
            continue;
        }
        let Some(p) = &e.path else { continue };
        let ps = p.to_string_lossy();
        if !is_memory_path(&ps, &core.paths.projects) {
            continue;
        }
        // `<projects>/<slug>/memory/<file>.md`: the slug is the third segment from the end.
        let n = norm_path(&ps);
        let Some(slug) = n.rsplit('/').nth(2) else { continue };
        if let Some(key) = by_lower.get(slug) {
            *usage.entry((*key).clone()).or_default() += 1;
        }
    }
    usage
}

const USAGE_WINDOW_MS: i64 = 30 * 86_400_000;

pub const HEALTH_KINDS: [HealthKind; 7] = [
    HealthKind::NotRecalled,
    HealthKind::BrokenLink,
    HealthKind::Orphan,
    HealthKind::NotInIndex,
    HealthKind::Duplicate,
    HealthKind::MissingPath,
    HealthKind::Contradiction,
];

pub fn health_kind_key(k: HealthKind) -> &'static str {
    match k {
        HealthKind::NotRecalled => "notRecalled",
        HealthKind::BrokenLink => "brokenLink",
        HealthKind::Orphan => "orphan",
        HealthKind::NotInIndex => "notInIndex",
        HealthKind::Duplicate => "duplicate",
        HealthKind::MissingPath => "missingPath",
        HealthKind::Contradiction => "contradiction",
    }
}

/// Shapes a report; `nodes` (the graph's memories) give each item its name and project.
pub fn health_dto(report: &HealthReport, nodes: &[Memory]) -> HealthDto {
    let by_path: HashMap<String, &Memory> = nodes.iter().map(|m| (norm_path(&id_of(&m.path)), m)).collect();
    let items: Vec<HealthItemDto> = report
        .items
        .iter()
        .map(|i| {
            let id = id_of(&i.memory);
            let m = by_path.get(&norm_path(&id));
            HealthItemDto {
                kind: health_kind_key(i.kind).into(),
                name: m.map(|m| m.name.clone()).unwrap_or_default(),
                project: m.map(|m| m.project.clone()).unwrap_or_default(),
                id,
                detail: i.detail.clone(),
                other: i.other.as_deref().map(id_of),
            }
        })
        .collect();
    let mut counts: HashMap<String, u32> = HEALTH_KINDS.iter().map(|k| (health_kind_key(*k).to_string(), 0)).collect();
    for i in &report.items {
        *counts.entry(health_kind_key(i.kind).to_string()).or_default() += 1;
    }
    HealthDto { items, coverage_days: report.coverage_days, not_recalled_active: report.not_recalled_active, counts }
}

pub fn memory_dto(core: &Core, path: &str, now: i64) -> Option<MemoryDto> {
    let cached = core.cache.get(path)?;
    let g = graph_dto(core, now);
    let id = id_of(&cached.mem.path);
    let node = g.nodes.into_iter().find(|n| n.id == id)?;
    let st = core.journal.aggregate().remove(&norm_path(&id)).unwrap_or_default();
    Some(MemoryDto {
        body: cached.mem.body.clone(),
        modified: cached.mem.modified.clone(),
        origin_session: cached.mem.origin_session.clone(),
        recalls: st.recalls,
        writes: st.writes,
        last_recall: st.last_recall,
        last_write: st.last_write,
        sessions: st.sessions,
        links_out: g.edges.iter().filter(|e| e.from == id).map(|e| e.to.clone()).collect(),
        links_in: g.edges.iter().filter(|e| e.to == id).map(|e| e.from.clone()).collect(),
        node,
    })
}

/// Ids of the memories whose name, description or body contains `query`, ignoring case.
/// An empty query matches nothing.
pub fn search_ids(core: &Core, query: &str) -> Vec<String> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = core
        .cache
        .memories()
        .iter()
        .filter(|m| [&m.name, &m.description, &m.body].iter().any(|s| s.to_lowercase().contains(&q)))
        .map(|m| id_of(&m.path))
        .collect();
    out.sort();
    out
}

/// Memory files, or a `CLAUDE.md` from `claude_md` (the graph's list). Local-disk
/// absolute `.md` paths only, no `..`; all lexical checks run before any filesystem access.
pub fn may_open(path: &str, projects: &Path, claude_md: &[String]) -> bool {
    let p = Path::new(path);
    if !is_md_path(path) || !is_local_disk_path(p) || p.components().any(|c| matches!(c, Component::ParentDir)) {
        return false;
    }
    let known_claude_md = claude_md.iter().any(|c| norm_path(c) == norm_path(path));
    (known_claude_md || is_memory_path(path, projects)) && p.is_file()
}

// ---------------------------------------------------------------- emission

/// One face of `mem://faces`: a live session with its display name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FaceDto {
    pub id: String,
    pub folder: String,
    pub name: String,
    /// Lowercase state key: `idle`, `think`, `read`, `write`, `run`, `error`, `done`, `wait`, `sleep`.
    pub state: String,
    pub detail: String,
    pub subagents: u32,
    pub last_ms: i64,
    /// When the session entered its current state (ms since epoch); the card shows how long it has waited.
    pub since_ms: i64,
    /// Files another live session edited too, a short time apart: names only, never a path.
    #[serde(default)]
    pub clashes: Vec<ClashDto>,
    /// What the last turn proves (`memcore_core::facts`): states, counts and file names only.
    #[serde(default)]
    pub verdict: Option<memcore_core::facts::Verdict>,
    /// Set while the session goes in circles (`memcore_core::looping`): counts and file names only.
    #[serde(default)]
    pub looping: Option<memcore_core::looping::Loop>,
    /// Risky things not yet seen, of the kinds the user asked for: times, counts and file names only.
    #[serde(default)]
    pub danger: Vec<memcore_core::danger::Alert>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClashDto {
    pub file: String,
    /// The other sessions' ids.
    pub with: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FacesDto {
    pub sessions: Vec<FaceDto>,
}

/// `mem://context`: the exact context of a session, read from its transcript (`tokens` / `limit`), or a
/// compaction (`compact`, no tokens: the next reading gives the new size). `limit` is `None` when it is not
/// certain (tokens only); `limit_source` says where it comes from: `"model"`, `"learned"` or `"setting"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextDto {
    pub session: String,
    pub tokens: Option<u64>,
    pub limit: Option<u64>,
    pub limit_source: Option<String>,
    pub compact: bool,
}

pub struct TauriEmit(pub AppHandle);

impl Emit for TauriEmit {
    fn graph(&self, g: &GraphDto) {
        let _ = self.0.emit("mem://graph", g);
    }
    fn event(&self, e: &MemEvent) {
        let _ = self.0.emit("mem://event", e);
    }
    fn brain(&self, online: bool) {
        let _ = self.0.emit("mem://brain", online);
    }
    fn health(&self, h: &HealthDto) {
        let _ = self.0.emit("mem://health", h);
    }
    fn tree(&self, t: &TreeDto) {
        let _ = self.0.emit("mem://tree", t);
    }
    fn tree_diff(&self, d: &TreeDiffDto) {
        let _ = self.0.emit("mem://tree-diff", d);
    }
    fn code(&self, c: &CodeEventDto) {
        let _ = self.0.emit("mem://code", c);
    }
    fn scan(&self, s: &memcore_core::codescan::CodeScan) {
        let _ = self.0.emit("mem://scan", s);
    }
    fn settings(&self, s: &SettingsDto) {
        let _ = self.0.emit("mem://settings", s);
    }
    fn faces(&self, f: &FacesDto) {
        let _ = self.0.emit("mem://faces", f);
    }
    fn context(&self, c: &ContextDto) {
        let _ = self.0.emit("mem://context", c);
    }
    fn tools(&self, t: &crate::tools::ToolsDto) {
        let _ = self.0.emit("mem://tools", t);
    }
    fn tool_progress(&self, p: &crate::tools::ToolProgressDto) {
        let _ = self.0.emit("mem://tool-progress", p);
    }
    fn coordination(&self, revision: u64) {
        let _ = self.0.emit("mem://coordination", revision);
    }
    fn coordination_news(&self, n: &[crate::coord::News]) {
        let _ = self.0.emit("mem://coordination-news", n);
    }
    fn projects(&self) {
        let _ = self.0.emit("mem://projects", ());
    }
}

// ---------------------------------------------------------------- commands

#[tauri::command]
pub fn get_graph(live: State<'_, Live>) -> GraphDto {
    live.graph()
}

/// Off the main thread: the "missing paths" check touches the (local) disk.
#[tauri::command]
pub async fn get_health(live: State<'_, Live>) -> Result<HealthDto, String> {
    let l = live.inner().clone();
    tauri::async_runtime::spawn_blocking(move || l.health())
        .await
        .map_err(|e| format!("health check interrupted: {e}"))
}

#[tauri::command]
pub fn get_memory(live: State<'_, Live>, path: String) -> Result<MemoryDto, String> {
    api::get_memory(&live, &path)
}

#[tauri::command]
pub async fn run_backfill(live: State<'_, Live>) -> Result<usize, String> {
    let l = live.inner().clone();
    tauri::async_runtime::spawn_blocking(move || l.backfill_now())
        .await
        .map_err(|e| format!("catch-up interrupted: {e}"))
}

#[tauri::command]
pub fn hooks_status(live: State<'_, Live>) -> Result<HookState, String> {
    api::hooks_status(&live)
}

#[tauri::command]
pub fn hooks_info(live: State<'_, Live>) -> Result<HooksInfoDto, String> {
    api::hooks_info(&live)
}

#[tauri::command]
pub fn hooks_install(live: State<'_, Live>) -> Result<Option<String>, String> {
    api::hooks_install(&live)
}

#[tauri::command]
pub fn hooks_uninstall(live: State<'_, Live>) -> Result<Option<String>, String> {
    api::hooks_uninstall(&live)
}

/// Off the main thread: the search scans every body.
#[tauri::command]
pub async fn search(live: State<'_, Live>, query: String) -> Result<Vec<String>, String> {
    let l = live.inner().clone();
    tauri::async_runtime::spawn_blocking(move || api::search(&l, &query))
        .await
        .map_err(|e| format!("search interrupted: {e}"))
}

#[tauri::command]
pub fn open_in_editor(app: AppHandle, live: State<'_, Live>, path: String) -> Result<(), String> {
    api::open_in_editor(&live, &path, |p| {
        app.opener().open_path(p, None::<&str>).map_err(|e| format!("cannot open: {e}"))
    })
}

#[tauri::command]
pub fn open_session_folder(app: AppHandle, live: State<'_, Live>, id: String) -> Result<(), String> {
    api::open_session_folder(&live, &id, |p| app.opener().open_path(p, None::<&str>).map_err(|e| format!("cannot open: {e}")))
}

/// Shows the live session in the Claude app. `not_in_app` when the app does not know it.
#[tauri::command]
pub async fn open_session(app: AppHandle, live: State<'_, Live>, id: String) -> Result<(), String> {
    let faces = live.faces();
    let dir = |key: &str| std::env::var_os(key).map(PathBuf::from);
    let roots = crate::control::app_session_roots(dir("LOCALAPPDATA").as_deref(), dir("APPDATA").as_deref());
    let link = crate::control::session_link(&faces, &roots, &id)?;
    app.opener().open_url(link, None::<&str>).map_err(|e| format!("cannot open: {e}"))
}

#[tauri::command]
pub fn set_notify_on_wait(live: State<'_, Live>, on: bool) -> Result<SettingsDto, String> {
    api::set_notify_on_wait(&live, on)
}

#[tauri::command]
pub fn set_notify_on_context(live: State<'_, Live>, on: bool) -> Result<SettingsDto, String> {
    api::set_notify_on_context(&live, on)
}

#[tauri::command]
pub fn set_danger_alert(live: State<'_, Live>, kind: String, on: bool) -> Result<SettingsDto, String> {
    api::set_danger_alert(&live, kind, on)
}

#[tauri::command]
pub fn seen_danger(live: State<'_, Live>, id: String, upto: u64) -> Result<(), String> {
    api::seen_danger(&live, id, upto)
}

#[tauri::command]
pub fn get_faces(live: State<'_, Live>) -> FacesDto {
    live.faces()
}

#[tauri::command]
pub fn get_settings(live: State<'_, Live>) -> SettingsDto {
    api::get_settings(&live)
}

/// Projects hidden in compact mode (only this field changes).
#[tauri::command]
pub fn set_hidden_projects(live: State<'_, Live>, slugs: Vec<String>) -> Result<(), String> {
    api::set_hidden_projects(&live, slugs)
}

/// Code tree roots (several allowed); returns the kept roots and the notices for the dropped ones.
#[tauri::command]
pub fn set_code_roots(live: State<'_, Live>, roots: Vec<String>) -> Result<RootsDto, String> {
    api::set_code_roots(&live, roots)
}

/// Mascot setting: `null`, `builtin:<name>` or a file path (validated before saving).
#[tauri::command]
pub fn set_mascot(live: State<'_, Live>, value: Option<String>) -> Result<(), String> {
    api::set_mascot(&live, value)
}

/// Face for a project folder; `null` clears it.
#[tauri::command]
pub fn set_face(live: State<'_, Live>, folder: String, face: Option<String>) -> Result<SettingsDto, String> {
    api::set_face(&live, &folder, face)
}

/// Faces board position of a project folder (fractions 0..1); `null` clears it.
#[tauri::command]
pub fn set_face_tile(live: State<'_, Live>, folder: String, pos: Option<TilePos>) -> Result<SettingsDto, String> {
    api::set_face_tile(&live, &folder, pos)
}

#[tauri::command]
pub fn clear_face_tiles(live: State<'_, Live>) -> Result<SettingsDto, String> {
    api::clear_face_tiles(&live)
}

#[tauri::command]
pub fn set_default_face(live: State<'_, Live>, face: String) -> Result<SettingsDto, String> {
    api::set_default_face(&live, face)
}

#[tauri::command]
pub fn set_corner_mode(live: State<'_, Live>, mode: String) -> Result<SettingsDto, String> {
    api::set_corner_mode(&live, mode)
}

#[tauri::command]
pub fn get_tools(live: State<'_, Live>) -> crate::tools::ToolsDto {
    crate::tools::state(&live)
}

#[tauri::command]
pub fn run_tool(live: State<'_, Live>, tool_id: String, scope: String, session: Option<String>, folder: Option<String>) -> Result<(), String> {
    crate::tools::run_tool(&live, &tool_id, crate::tools::parse_scope(&scope)?, session, folder)
}

#[tauri::command]
pub fn stop_tool(live: State<'_, Live>, token: u64) {
    live.tools.stop(token);
}

#[tauri::command]
pub fn delete_report(live: State<'_, Live>, id: String) -> Result<(), String> {
    crate::tools::delete_report(&live, &id)
}

#[tauri::command]
pub fn clear_reports(live: State<'_, Live>) -> Result<usize, String> {
    crate::tools::clear_reports(&live)
}

#[tauri::command]
pub fn get_report(live: State<'_, Live>, id: String) -> Result<memcore_core::tools::Report, String> {
    crate::tools::get_report(&live, &id)
}

#[tauri::command]
pub fn open_finding(app: AppHandle, live: State<'_, Live>, path: String, line: u32) -> Result<(), String> {
    crate::tools::open_finding(&live, &path, line, |p, l| {
        crate::tools::open_in_code(p, l).or_else(|_| app.opener().open_path(p, None::<&str>).map_err(|e| format!("cannot open: {e}")))
    })
}

#[tauri::command]
pub fn set_tools(live: State<'_, Live>, tools: Vec<memcore_core::tools::ToolDef>) -> Result<SettingsDto, String> {
    api::set_tools(&live, tools)
}

#[tauri::command]
pub fn import_tools(live: State<'_, Live>, json: String, apply: bool) -> Result<ImportDto, String> {
    api::import_tools(&live, json, apply)
}

#[tauri::command]
pub fn set_visual_style(live: State<'_, Live>, style: String) -> Result<SettingsDto, String> {
    api::set_visual_style(&live, style)
}

#[tauri::command]
pub fn set_context_limit(live: State<'_, Live>, limit: String) -> Result<SettingsDto, String> {
    api::set_context_limit(&live, limit)
}

#[tauri::command]
pub fn get_mascot(live: State<'_, Live>) -> Result<Option<crate::mascot::MascotDto>, String> {
    api::get_mascot(&live)
}

#[tauri::command]
pub fn list_mascots() -> Vec<String> {
    api::list_mascots()
}

/// `"full"` or `"compact"`: shows that mode's window and hides the other.
#[tauri::command]
pub fn switch_mode(app: AppHandle, mode: String) -> Result<(), String> {
    let mode = crate::tray::Mode::parse(&mode).ok_or_else(|| format!("unknown mode: {mode}"))?;
    crate::tray::show_mode(&app, mode);
    Ok(())
}

/// Code tree of the overview (empty `nodes` until the first scan, which runs on its own thread).
#[tauri::command]
pub fn get_tree(live: State<'_, Live>) -> TreeDto {
    live.tree()
}

/// Coordination snapshot; `open` says the view is on screen. Never reads the disk by itself.
#[tauri::command]
pub async fn get_coordination(coord: State<'_, crate::coord::Coord>, open: bool) -> Result<crate::coord::Snapshot, String> {
    let c = coord.inner().clone();
    tauri::async_runtime::spawn_blocking(move || c.get(open)).await.map_err(|e| e.to_string())
}

/// Changes the coordination settings (writes `coordination.json`); gives the new snapshot or a problem code.
#[tauri::command]
pub async fn set_coordination(coord: State<'_, crate::coord::Coord>, change: serde_json::Value) -> Result<crate::coord::Snapshot, String> {
    let c = coord.inner().clone();
    tauri::async_runtime::spawn_blocking(move || c.set(change)).await.map_err(|_| "panics".to_string())?
}

/// Coordination alerts the user looked at (`seen: false` takes it back). Identifiers only; writes the app's own journal.
#[tauri::command]
pub async fn mark_coordination_alerts(coord: State<'_, crate::coord::Coord>, ids: Vec<String>, seen: bool) -> Result<crate::coord::Snapshot, String> {
    let c = coord.inner().clone();
    tauri::async_runtime::spawn_blocking(move || c.mark(&ids, seen)).await.map_err(|e| e.to_string())
}

/// Projects page: the settings, the newest project diagnosis and the run in progress. Reads the disk.
#[tauri::command]
pub async fn get_projects(projects: State<'_, crate::projects::Projects>) -> Result<crate::projects::Snapshot, String> {
    let p = projects.inner().clone();
    tauri::async_runtime::spawn_blocking(move || p.get()).await.map_err(|e| e.to_string())
}

/// Changes the settings of the Projects page (writes `projects.json`); gives the new snapshot or a problem code.
#[tauri::command]
pub async fn set_projects(projects: State<'_, crate::projects::Projects>, change: serde_json::Value) -> Result<crate::projects::Snapshot, String> {
    let p = projects.inner().clone();
    tauri::async_runtime::spawn_blocking(move || p.set(change)).await.map_err(|_| "panics".to_string())?
}

/// Starts the user's Doctor script; `mem://projects` tells when it ends.
#[tauri::command]
pub async fn run_projects(projects: State<'_, crate::projects::Projects>, options: crate::projects::Options) -> Result<crate::projects::Run, String> {
    let p = projects.inner().clone();
    tauri::async_runtime::spawn_blocking(move || p.start(options)).await.map_err(|_| "panics".to_string())?
}

/// Stops the diagnosis in progress; the last report stays.
#[tauri::command]
pub fn stop_projects(projects: State<'_, crate::projects::Projects>) -> crate::projects::Run {
    projects.stop()
}

/// Figures of the "Code & memory" panel for the whole code root: the brain's own scan when it has one,
/// otherwise this app's walk (same rules). Reads the disk, so it runs off the main thread.
#[tauri::command]
pub async fn get_code_scan(live: State<'_, Live>) -> Result<Option<memcore_core::codescan::CodeScan>, String> {
    let l = live.inner().clone();
    tauri::async_runtime::spawn_blocking(move || l.code_scan()).await.map_err(|e| e.to_string())
}

/// Version shown in the title bar: the app version, then the number of the local update when the build was given one
/// (`AI_INTERACT_BUILD`, set at compile time).
pub fn version_label(build: Option<&str>) -> String {
    match build.map(str::trim).filter(|b| !b.is_empty()) {
        Some(b) => format!("v{} · {b}", env!("CARGO_PKG_VERSION")),
        None => format!("v{}", env!("CARGO_PKG_VERSION")),
    }
}

#[tauri::command]
pub fn app_version() -> String {
    version_label(option_env!("AI_INTERACT_BUILD"))
}

#[tauri::command]
pub fn brain_online(live: State<'_, Live>) -> bool {
    live.lock().brain_online
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn version_label_adds_the_local_update_only_when_there_is_one() {
        let app = concat!("v", env!("CARGO_PKG_VERSION"));
        assert_eq!(version_label(None), app);
        assert_eq!(version_label(Some("  ")), app);
        assert_eq!(version_label(Some("17.14")), format!("{app} · 17.14"));
    }

    fn write_settings(dir: &Path, json: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("settings.json"), json).unwrap();
    }

    #[test]
    fn import_copies_chosen_fields_only() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, to) = (tmp.path().join("from"), tmp.path().join("to"));
        write_settings(
            &from,
            r#"{"hiddenProjects":["P1"],"nicknames":{"P1":"One"},"compactBounds":{"x":1,"y":2,"width":300,"height":300},
            "codeRoots":["C:/code"],"mascot":"builtin:robot","autostart":true,"shortcut":"Ctrl+Alt+M","clickThrough":true}"#,
        );
        assert!(import_memory_core(&from, &to));
        let s = SettingsDto::load(&to);
        assert_eq!(s.hidden_projects, vec!["P1"]);
        assert_eq!(s.nicknames["P1"], "One");
        assert_eq!(s.compact_bounds.unwrap().width, 300);
        assert_eq!(s.code_roots, vec!["C:/code"]);
        assert_eq!(s.mascot.as_deref(), Some("builtin:robot"));
        assert!(!s.autostart);
        assert_eq!(s.shortcut, "Ctrl+Alt+I");
        assert!(!s.click_through);
    }

    #[test]
    fn import_never_overwrites_existing_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, to) = (tmp.path().join("from"), tmp.path().join("to"));
        write_settings(&from, r#"{"hiddenProjects":["P1"]}"#);
        write_settings(&to, r#"{"hiddenProjects":["mine"]}"#);
        assert!(!import_memory_core(&from, &to));
        assert_eq!(std::fs::read_to_string(to.join("settings.json")).unwrap(), r#"{"hiddenProjects":["mine"]}"#);
    }

    #[test]
    fn import_ignores_missing_or_invalid_source() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, to) = (tmp.path().join("from"), tmp.path().join("to"));
        assert!(!import_memory_core(&from, &to));
        assert!(!to.join("settings.json").exists());
        write_settings(&from, "not json");
        assert!(!import_memory_core(&from, &to));
        assert!(!to.join("settings.json").exists());
        assert_eq!(std::fs::read(from.join("settings.json")).unwrap(), b"not json");
        let names: Vec<_> = std::fs::read_dir(&from).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 1, "source folder untouched: {names:?}");
    }

    #[test]
    fn may_open_only_memories_and_claude_md() {
        let tmp = tempfile::tempdir().unwrap();
        let projects = tmp.path().join("projects");
        let mem_dir = projects.join("P").join("memory");
        std::fs::create_dir_all(&mem_dir).unwrap();
        let mem = mem_dir.join("a.md");
        let claude = tmp.path().join("CLAUDE.md");
        let other = tmp.path().join("evil.md");
        for f in [&mem, &claude, &other] {
            std::fs::write(f, "x").unwrap();
        }
        let other_claude = tmp.path().join("sub").join("CLAUDE.md");
        std::fs::create_dir_all(other_claude.parent().unwrap()).unwrap();
        std::fs::write(&other_claude, "x").unwrap();
        let known = vec![claude.to_string_lossy().into_owned()];
        assert!(may_open(&mem.to_string_lossy(), &projects, &known));
        assert!(may_open(&claude.to_string_lossy(), &projects, &known));
        assert!(!may_open(&other_claude.to_string_lossy(), &projects, &known), "CLAUDE.md not in the list");
        assert!(!may_open(&other.to_string_lossy(), &projects, &known));
        assert!(!may_open(&mem_dir.join("missing.md").to_string_lossy(), &projects, &known));
        let sneaky = projects.join("..").join("memory").join("a.md");
        assert!(!may_open(&sneaky.to_string_lossy(), &projects, &known));
        assert!(!may_open("memory/a.md", &projects, &known), "relative path");
        // A listed path that is not a `.md` file is never opened (e.g. an executable).
        let exe = tmp.path().join("run.exe");
        std::fs::write(&exe, "x").unwrap();
        let listed = vec![exe.to_string_lossy().into_owned()];
        assert!(!may_open(&exe.to_string_lossy(), &projects, &listed), "not .md");
    }

    #[cfg(windows)]
    #[test]
    fn unc_and_device_paths_are_never_local() {
        for p in [
            r"\\evil.example\s\CLAUDE.md",
            r"\\?\UNC\evil.example\s\CLAUDE.md",
            r"\\.\pipe\CLAUDE.md",
            r"C:CLAUDE.md",
            r"\CLAUDE.md",
        ] {
            assert!(!is_local_disk_path(Path::new(p)), "{p}");
            let unc_list = vec![p.to_string()];
            assert!(!may_open(p, Path::new(r"C:\x\projects"), &unc_list), "{p}");
        }
        assert!(is_local_disk_path(Path::new(r"C:\Users\x\CLAUDE.md")));
        assert!(is_local_disk_path(Path::new(r"\\?\C:\Users\x\CLAUDE.md")));
    }

    #[test]
    fn graph_dto_shapes_nodes_ghosts_projects_and_memory() {
        let tmp = tempfile::tempdir().unwrap();
        let projects = tmp.path().join(".claude").join("projects");
        let dir = projects.join("C--Projects").join("memory");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(tmp.path().join(".claude").join("CLAUDE.md"), "x").unwrap();
        std::fs::write(dir.join("MEMORY.md"), "- [[a]]\n").unwrap();
        std::fs::write(dir.join("a.md"), "---\nname: a\nmetadata:\n  type: feedback\n---\nsee [[b]] and [[nowhere]]\n").unwrap();
        std::fs::write(dir.join("b.md"), "---\nname: b\ntype: user\n---\nbody b\n").unwrap();
        let paths = crate::live::Paths {
            projects: projects.clone(),
            settings: tmp.path().join("settings.json"),
            data: tmp.path().join("data"),
            hook_exe: tmp.path().join("ai-interact-hook.exe"),
            port: 0,
            import_from: None,
        };
        let (mut core, needs_backfill) = Core::open(paths).unwrap();
        assert!(needs_backfill);
        core.settings.nicknames.insert("C--Projects".into(), "Projects".into());
        let b = dir.join("b.md");
        let now = now_ms();
        core.ingest(vec![MemEvent {
            kind: MemEventKind::Recall,
            path: Some(b.clone()),
            session: Some("s1".into()),
            ts_ms: now,
            tool_use_id: Some("t1".into()),
            detail: None,
        }]);

        let g = graph_dto(&core, now);
        assert_eq!(g.nodes.len(), 4, "MEMORY.md, a, b, ghost");
        let a = g.nodes.iter().find(|n| n.name == "a").unwrap();
        assert_eq!((a.mtype.as_str(), a.color_key.as_str()), ("feedback", "orange"));
        let bn = g.nodes.iter().find(|n| n.name == "b").unwrap();
        assert_eq!((bn.color_key.as_str(), bn.recalls), ("green", 1));
        assert_eq!(bn.size, 2.0);
        assert_eq!(bn.glow, 1.0);
        let ghost = g.nodes.iter().find(|n| n.ghost.is_some()).unwrap();
        assert_eq!(ghost.id, "ghost:C--Projects:nowhere");
        assert_eq!((ghost.ghost.as_deref(), ghost.color_key.as_str()), (Some("missing"), "grey"));
        assert!(g.edges.contains(&EdgeDto { from: a.id.clone(), to: bn.id.clone() }));
        assert!(g.edges.contains(&EdgeDto { from: a.id.clone(), to: ghost.id.clone() }));
        assert_eq!(g.projects.len(), 1);
        assert_eq!((g.projects[0].label.as_str(), g.projects[0].count), ("Projects", 2));
        assert_eq!(g.claude_md.len(), 1);
        if cfg!(windows) {
            core.ingest(vec![MemEvent {
                kind: MemEventKind::ClaudeMdLoad,
                path: Some(PathBuf::from(r"\\evil.example\s\CLAUDE.md")),
                session: Some("s1".into()),
                ts_ms: now,
                tool_use_id: None,
                detail: None,
            }]);
            assert_eq!(graph_dto(&core, now).claude_md.len(), 1, "UNC CLAUDE.md dropped");
        }
        assert_eq!(g.sessions, vec!["s1".to_string()]);

        let json = serde_json::to_value(&g).unwrap();
        assert!(json.get("claudeMd").is_some());
        assert!(json["nodes"][0].get("colorKey").is_some() && json["nodes"][0].get("lastActivity").is_some());

        let m = memory_dto(&core, &b.to_string_lossy(), now).unwrap();
        assert_eq!(m.body, "body b\n");
        assert_eq!(m.links_in, vec![a.id.clone()]);
        assert!(m.links_out.is_empty());
        assert_eq!(m.sessions, vec!["s1".to_string()]);
        assert!(memory_dto(&core, "nope.md", now).is_none());
    }

    fn core_with(files: &[(&str, &str, &str)]) -> (tempfile::TempDir, Core) {
        let tmp = tempfile::tempdir().unwrap();
        let projects = tmp.path().join(".claude").join("projects");
        for (slug, file, text) in files {
            let dir = projects.join(slug).join("memory");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(file), text).unwrap();
        }
        let paths = crate::live::Paths {
            projects,
            settings: tmp.path().join("settings.json"),
            data: tmp.path().join("data"),
            hook_exe: tmp.path().join("ai-interact-hook.exe"),
            port: 0,
            import_from: None,
        };
        let (core, _) = Core::open(paths).unwrap();
        (tmp, core)
    }

    #[test]
    fn ambiguous_ghost_lists_its_candidates() {
        let (_tmp, core) = core_with(&[
            ("P1", "a.md", "---\nname: a\ntype: user\n---\nsee [[dup]]\n"),
            ("P2", "dup.md", "---\nname: dup\ntype: user\n---\none\n"),
            ("P3", "dup.md", "---\nname: dup\ntype: user\n---\ntwo\n"),
        ]);
        let g = graph_dto(&core, now_ms());
        let ghost = g.nodes.iter().find(|n| n.ghost.as_deref() == Some("ambiguous")).unwrap();
        assert_eq!(ghost.id, "ghost:P1:dup");
        let dups: Vec<&String> = g.nodes.iter().filter(|n| n.name == "dup" && n.ghost.is_none()).map(|n| &n.id).collect();
        assert_eq!(dups.len(), 2);
        let mut cands: Vec<&String> = ghost.candidates.iter().collect();
        cands.sort();
        let mut want = dups.clone();
        want.sort();
        assert_eq!(cands, want);
        assert!(g.nodes.iter().filter(|n| n.ghost.is_none()).all(|n| n.candidates.is_empty()));
        let json = serde_json::to_value(ghost).unwrap();
        assert_eq!(json["candidates"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn search_matches_name_description_and_body_ignoring_case() {
        let (_tmp, core) = core_with(&[
            ("P1", "codesign-rule.md", "---\nname: codesign-rule\ndescription: no signing\ntype: feedback\n---\nnothing\n"),
            ("P1", "desc.md", "---\nname: desc\ndescription: CODESIGN signature refused\ntype: user\n---\nx\n"),
            ("P1", "body.md", "---\nname: body\ntype: user\n---\nWe do not sign (CodeSign).\n"),
            ("P1", "other.md", "---\nname: other\ntype: user\n---\nunrelated\n"),
        ]);
        let hits = search_ids(&core, "  codesign ");
        let names: Vec<String> = hits
            .iter()
            .map(|id| Path::new(id).file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 3, "{names:?}");
        for n in ["codesign-rule", "desc", "body"] {
            assert!(names.iter().any(|x| x == n), "{n} in {names:?}");
        }
        assert!(search_ids(&core, "").is_empty());
        assert!(search_ids(&core, "   ").is_empty());
        assert!(search_ids(&core, "missing-xyz").is_empty());
    }

    #[test]
    fn settings_defaults_and_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let d = SettingsDto::load(tmp.path());
        assert_eq!(d.shortcut, "Ctrl+Alt+I");
        assert!(d.hidden_projects.is_empty() && !d.click_through && !d.autostart && d.compact_bounds.is_none());
        let mut s = d.clone();
        s.nicknames.insert("C--Projects".into(), "Projects".into());
        s.hidden_projects.push("C--Projects".into());
        s.compact_bounds = Some(Bounds { x: -1200, y: 40, width: 360, height: 380 });
        s.save(tmp.path()).unwrap();
        assert_eq!(SettingsDto::load(tmp.path()), s);
        let json = serde_json::to_value(&s).unwrap();
        for k in ["hiddenProjects", "compactBounds", "clickThrough", "shortcut", "autostart", "nicknames"] {
            assert!(json.get(k).is_some(), "{k}");
        }
        assert_eq!(json["compactBounds"]["width"], 360);
        assert!(json.get("compactFilter").is_none());
    }

    #[test]
    fn old_settings_file_loads_and_drops_compact_filter() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("settings.json"),
            "\u{feff}{\"compactFilter\":[\"P1\"],\"clickThrough\":true,\"nicknames\":{\"C--Projects\":\"Projects\"},\"shortcut\":\"Ctrl+Alt+K\"}",
        )
        .unwrap();
        let s = SettingsDto::load(tmp.path());
        assert!(s.click_through);
        assert_eq!(s.shortcut, "Ctrl+Alt+K");
        assert_eq!(s.nicknames.get("C--Projects").map(String::as_str), Some("Projects"));
        assert!(s.hidden_projects.is_empty(), "compactFilter ignored, nothing hidden");
        assert!(!s.autostart && s.compact_bounds.is_none());
    }

    #[test]
    fn invalid_settings_file_is_set_aside_not_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("settings.json");
        std::fs::write(&file, "{\"nicknames\": {\"C--Projects\": \"Projects\"},, oops").unwrap();
        let s = SettingsDto::load(tmp.path());
        assert_eq!(s, SettingsDto::default());
        assert!(!file.exists(), "invalid file moved away");
        let aside: Vec<PathBuf> = std::fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("settings.json.invalid-"))
            .collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(std::fs::read_to_string(&aside[0]).unwrap(), "{\"nicknames\": {\"C--Projects\": \"Projects\"},, oops");
        // A later save does not touch the set-aside copy.
        s.save(tmp.path()).unwrap();
        assert!(aside[0].exists());
        // Missing file: defaults, nothing set aside.
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(SettingsDto::load(empty.path()), SettingsDto::default());
        assert_eq!(std::fs::read_dir(empty.path()).unwrap().count(), 0);
    }

    #[test]
    fn update_settings_changes_one_field_and_persists() {
        let (_tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let data = core.paths.data.clone();
        let live = Live::new(core, Arc::new(NoEmit));
        update_settings(&live, |s| s.shortcut = "Ctrl+Alt+K".into()).unwrap();
        let out = update_settings(&live, |s| s.hidden_projects = vec!["P1".into()]).unwrap();
        assert_eq!((out.shortcut.as_str(), out.hidden_projects.len()), ("Ctrl+Alt+K", 1));
        assert_eq!(SettingsDto::load(&data), out);
        assert_eq!(live.lock().settings, out);
    }

    #[test]
    fn unknown_corner_mode_on_disk_becomes_faces() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("settings.json"), "{\"cornerMode\":\"3d\"}").unwrap();
        assert_eq!(SettingsDto::load(tmp.path()).corner_mode, "faces");
        std::fs::write(tmp.path().join("settings.json"), "{\"cornerMode\":\"brain\"}").unwrap();
        assert_eq!(SettingsDto::load(tmp.path()).corner_mode, "brain");
    }

    #[test]
    fn context_limit_setting_and_learned_limits() {
        use memcore_core::context::{DEFAULT_LIMIT, LARGE_LIMIT};
        let d = SettingsDto::default();
        assert_eq!(d.context_limit, "auto");
        assert_eq!(d.limit_policy().setting, None);
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("settings.json"), r#"{"contextLimit":"1m","contextLearned":{"claude-opus-5-5":268722,"":5,"x":0}}"#).unwrap();
        let s = SettingsDto::load(tmp.path());
        assert_eq!(s.limit_policy().setting, Some(LARGE_LIMIT));
        assert_eq!(s.context_learned.into_iter().collect::<Vec<_>>(), vec![("claude-opus-5-5".to_string(), 268_722)]);
        std::fs::write(tmp.path().join("settings.json"), r#"{"contextLimit":"200k"}"#).unwrap();
        assert_eq!(SettingsDto::load(tmp.path()).limit_policy().setting, Some(DEFAULT_LIMIT));
        std::fs::write(tmp.path().join("settings.json"), r#"{"contextLimit":"huge"}"#).unwrap();
        assert_eq!(SettingsDto::load(tmp.path()).context_limit, "auto");
        let json = serde_json::to_value(SettingsDto::default()).unwrap();
        assert_eq!(json["contextLimit"], "auto");
        assert!(json["contextLearned"].as_object().unwrap().is_empty());
    }

    #[test]
    fn visual_style_defaults_and_unknown_on_disk() {
        assert_eq!(SettingsDto::default().visual_style, "neural");
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("settings.json"), "{\"cornerMode\":\"brain\"}").unwrap();
        assert_eq!(SettingsDto::load(tmp.path()).visual_style, "neural", "older file: default");
        std::fs::write(tmp.path().join("settings.json"), "{\"visualStyle\":\"strings\"}").unwrap();
        assert_eq!(SettingsDto::load(tmp.path()).visual_style, "strings");
        for (style, now) in [("atom", "atom"), ("tokamak", "tokamak"), ("circuit", "strings"), ("helix", "atom"), ("swarm", "tokamak")] {
            std::fs::write(tmp.path().join("settings.json"), format!("{{\"visualStyle\":\"{style}\"}}")).unwrap();
            assert_eq!(SettingsDto::load(tmp.path()).visual_style, now, "saved as {style}");
        }
        std::fs::write(tmp.path().join("settings.json"), "{\"visualStyle\":\"vapor\"}").unwrap();
        assert_eq!(SettingsDto::load(tmp.path()).visual_style, "neural");
        let json = serde_json::to_value(SettingsDto::default()).unwrap();
        assert_eq!(json["visualStyle"], "neural");
    }

    #[test]
    fn face_settings_defaults() {
        let d = SettingsDto::default();
        assert_eq!(d.default_face, "blob");
        assert!(d.faces.is_empty());
        assert_eq!(d.corner_mode, "faces");
        assert_eq!(d.faces_shortcut, "Ctrl+Alt+F");
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("settings.json"), "{\"shortcut\":\"Ctrl+Alt+K\"}").unwrap();
        let s = SettingsDto::load(tmp.path());
        assert_eq!((s.default_face.as_str(), s.corner_mode.as_str(), s.faces_shortcut.as_str()), ("blob", "faces", "Ctrl+Alt+F"));
        assert!(s.faces.is_empty());
        let json = serde_json::to_value(&d).unwrap();
        for k in ["defaultFace", "faces", "cornerMode", "facesShortcut"] {
            assert!(json.get(k).is_some(), "{k}");
        }
    }

    #[test]
    fn set_face_normalizes_and_clears() {
        let (_tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let data = core.paths.data.clone();
        let live = Live::new(core, Arc::new(NoEmit));
        let out = api::set_face(&live, "D:\\Code\\X\\", Some("cat".into())).unwrap();
        assert_eq!(out.faces.get("d:/code/x").map(String::as_str), Some("cat"));
        assert_eq!(out.faces.len(), 1);
        assert_eq!(SettingsDto::load(&data).faces.get("d:/code/x").map(String::as_str), Some("cat"));
        // The same folder written differently replaces the entry.
        api::set_face(&live, "d:/code/x/", Some("robot".into())).unwrap();
        assert_eq!(live.lock().settings.faces.len(), 1);
        assert_eq!(live.lock().settings.faces["d:/code/x"], "robot");
        let out = api::set_face(&live, "D:\\Code\\X", None).unwrap();
        assert!(out.faces.is_empty());
        assert!(SettingsDto::load(&data).faces.is_empty());
        assert_eq!(face_key("D:\\Code\\X\\"), "d:/code/x");
    }

    #[test]
    fn face_tile_set_clamps_and_normalizes() {
        let (_tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let data = core.paths.data.clone();
        let live = Live::new(core, Arc::new(NoEmit));
        let out = api::set_face_tile(&live, "D:\\Code\\X\\", Some(TilePos { x: 0.25, y: 0.5 })).unwrap();
        assert_eq!(out.face_tiles.get("d:/code/x"), Some(&TilePos { x: 0.25, y: 0.5 }));
        assert_eq!(SettingsDto::load(&data).face_tiles, out.face_tiles);
        // Same folder written differently replaces the entry; out-of-range values are clamped.
        let out = api::set_face_tile(&live, "d:/code/x/", Some(TilePos { x: -3.0, y: 7.0 })).unwrap();
        assert_eq!(out.face_tiles.len(), 1);
        assert_eq!(out.face_tiles["d:/code/x"], TilePos { x: 0.0, y: 1.0 });
        // Refused: non-finite value, empty folder. Nothing is written.
        assert!(api::set_face_tile(&live, "C:/p", Some(TilePos { x: f64::NAN, y: 0.1 })).is_err());
        assert!(api::set_face_tile(&live, "", Some(TilePos { x: 0.1, y: 0.1 })).is_err());
        assert_eq!(live.lock().settings.face_tiles.len(), 1);
    }

    #[test]
    fn face_tile_none_clears_one_and_clear_empties() {
        let (_tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let data = core.paths.data.clone();
        let live = Live::new(core, Arc::new(NoEmit));
        api::set_face_tile(&live, "C:/a", Some(TilePos { x: 0.1, y: 0.2 })).unwrap();
        api::set_face_tile(&live, "C:/b", Some(TilePos { x: 0.3, y: 0.4 })).unwrap();
        let out = api::set_face_tile(&live, "C:\\A\\", None).unwrap();
        assert_eq!(out.face_tiles.keys().collect::<Vec<_>>(), vec!["c:/b"]);
        let out = api::clear_face_tiles(&live).unwrap();
        assert!(out.face_tiles.is_empty());
        assert!(SettingsDto::load(&data).face_tiles.is_empty());
    }

    #[test]
    fn face_tiles_load_drops_bad_values_and_clamps() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("settings.json"),
            r#"{"faceTiles":{"c:/ok":{"x":0.5,"y":0.5},"c:/big":{"x":9,"y":-2},"c:/odd":{"x":0.2,"y":0.3}}}"#,
        )
        .unwrap();
        let s = SettingsDto::load(tmp.path());
        assert_eq!(s.face_tiles["c:/ok"], TilePos { x: 0.5, y: 0.5 });
        assert_eq!(s.face_tiles["c:/big"], TilePos { x: 1.0, y: 0.0 });
        assert_eq!(s.face_tiles.len(), 3);
        // JSON cannot carry NaN/inf: the loader's filter is checked on the helper itself.
        assert!(TilePos { x: f64::NAN, y: 0.1 }.clamped().is_none());
        assert!(TilePos { x: 0.1, y: f64::INFINITY }.clamped().is_none());
        assert!(SettingsDto::default().face_tiles.is_empty());
        assert!(serde_json::to_value(SettingsDto::default()).unwrap().get("faceTiles").is_some());
    }

    #[test]
    fn unknown_face_or_mode_is_refused() {
        let (_tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let data = core.paths.data.clone();
        let live = Live::new(core, Arc::new(NoEmit));
        api::set_face(&live, "C:/p", Some("cat".into())).unwrap();
        let file = data.join("settings.json");
        let before = std::fs::read(&file).unwrap();
        assert_eq!(api::set_face(&live, "C:/p", Some("dog".into())).unwrap_err(), "unknown face: dog");
        assert_eq!(api::set_default_face(&live, "dog".into()).unwrap_err(), "unknown face: dog");
        assert_eq!(api::set_corner_mode(&live, "3d".into()).unwrap_err(), "unknown corner mode: 3d");
        assert_eq!(api::set_visual_style(&live, "vapor".into()).unwrap_err(), "unknown visual style: vapor");
        assert_eq!(api::set_context_limit(&live, "2m".into()).unwrap_err(), "unknown context limit: 2m");
        assert_eq!(std::fs::read(&file).unwrap(), before);
        assert_eq!(live.lock().settings, SettingsDto::load(&data));
        api::set_default_face(&live, "ghost".into()).unwrap();
        assert_eq!(live.lock().settings.default_face, "ghost");
    }

    #[test]
    fn settings_without_tools_get_presets() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("settings.json"), "{\"defaultFace\":\"cat\"}").unwrap();
        let s = SettingsDto::load(tmp.path());
        let ids: Vec<&str> = s.tools.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["gitleaks", "ruff", "cargo-audit"]);
    }

    #[test]
    fn import_tools_previews_without_saving_then_applies() {
        let (_tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let live = Live::new(core, Arc::new(NoEmit));
        let json = r#"[{"id":"mine","name":"Mine","command":"c","scopes":["once"]},{"name":"","command":"x"}]"#;
        let before = live.lock().settings.tools.len();
        let prev = api::import_tools(&live, json.into(), false).unwrap();
        assert_eq!((prev.added.as_slice(), prev.skipped), (&["mine".to_string()][..], 1));
        assert!(prev.settings.is_none());
        assert_eq!(live.lock().settings.tools.len(), before, "preview saves nothing");
        let done = api::import_tools(&live, json.into(), true).unwrap();
        assert_eq!(live.lock().settings.tools.len(), before + 1);
        assert!(done.settings.unwrap().tools.iter().any(|t| t.id == "mine"));
        assert!(api::import_tools(&live, "nope".into(), true).is_err());
    }

    #[test]
    fn set_tools_sanitizes_and_saves() {
        let (_tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let data = core.paths.data.clone();
        let live = Live::new(core, Arc::new(NoEmit));
        let bad = memcore_core::tools::ToolDef { name: "  ".into(), command: "x".into(), ..Default::default() };
        let good = memcore_core::tools::ToolDef {
            name: "Mine".into(),
            command: "mytool".into(),
            timeout_secs: 99999,
            ..Default::default()
        };
        let out = api::set_tools(&live, vec![bad, good]).unwrap();
        assert_eq!(out.tools.len(), 1);
        assert_eq!(out.tools[0].timeout_secs, 1800);
        assert_eq!(SettingsDto::load(&data).tools, out.tools);
        assert_eq!(live.lock().settings.tools, out.tools);
    }

    #[test]
    fn set_corner_mode_emits_settings() {
        struct Rec(std::sync::Mutex<Vec<SettingsDto>>);
        impl Emit for Rec {
            fn graph(&self, _: &GraphDto) {}
            fn event(&self, _: &MemEvent) {}
            fn brain(&self, _: bool) {}
            fn health(&self, _: &HealthDto) {}
            fn tree(&self, _: &TreeDto) {}
            fn tree_diff(&self, _: &TreeDiffDto) {}
            fn code(&self, _: &CodeEventDto) {}
            fn settings(&self, s: &SettingsDto) {
                self.0.lock().unwrap().push(s.clone());
            }
        }
        let (_tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let rec = Arc::new(Rec(Default::default()));
        let live = Live::new(core, rec.clone());
        api::set_corner_mode(&live, "brain".into()).unwrap();
        api::set_default_face(&live, "sphere".into()).unwrap();
        api::set_face(&live, "C:/p", Some("cat".into())).unwrap();
        assert!(api::set_corner_mode(&live, "x".into()).is_err());
        api::set_visual_style(&live, "strings".into()).unwrap();
        assert!(api::set_visual_style(&live, "x".into()).is_err());
        let seen = rec.0.lock().unwrap();
        assert_eq!(seen.len(), 4, "one emit per successful change, none for a refusal");
        assert_eq!(seen[3].visual_style, "strings");
        assert_eq!(seen[0].corner_mode, "brain");
        assert_eq!(seen[1].default_face, "sphere");
        assert_eq!(seen[2].faces["c:/p"], "cat");
    }

    #[test]
    fn install_copies_relay_to_data_bin() {
        let (tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let paths = core.paths.clone();
        std::fs::write(&paths.hook_exe, b"relay v1").unwrap();
        let live = Live::new(core, Arc::new(NoEmit));
        let stable = crate::live::stable_hook_exe(&paths.data);
        assert_eq!(stable, paths.data.join("bin").join(crate::live::HOOK_EXE_NAME));

        api::hooks_install(&live).unwrap();
        assert_eq!(std::fs::read(&stable).unwrap(), b"relay v1");
        let settings: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&paths.settings).unwrap()).unwrap();
        let cmd = settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"].as_str().unwrap().to_string();
        assert_eq!(cmd, hooks::hook_command(&stable));
        assert_eq!(api::hooks_status(&live).unwrap(), HookState::Installed);
        assert_eq!(api::hooks_info(&live).unwrap().state, HookState::Installed);

        // Same relay again: succeeds, no .tmp left behind.
        api::hooks_install(&live).unwrap();
        assert_eq!(std::fs::read(&stable).unwrap(), b"relay v1");
        assert!(!stable.with_file_name(format!("{}.tmp", crate::live::HOOK_EXE_NAME)).exists());

        // A newer relay (the app was rebuilt) asks for a repair, which overwrites the stable copy.
        std::fs::write(&paths.hook_exe, b"relay v2").unwrap();
        assert_eq!(api::hooks_status(&live).unwrap(), HookState::Stale);
        assert_eq!(api::hooks_info(&live).unwrap().state, HookState::Stale);
        api::hooks_install(&live).unwrap();
        assert_eq!(std::fs::read(&stable).unwrap(), b"relay v2");
        assert_eq!(api::hooks_status(&live).unwrap(), HookState::Installed);
        assert!(!stable.with_file_name(format!("{}.tmp", crate::live::HOOK_EXE_NAME)).exists());

        // A failed copy returns the error and changes nothing.
        let before = std::fs::read_to_string(&paths.settings).unwrap();
        std::fs::remove_file(&paths.hook_exe).unwrap();
        assert_eq!(api::hooks_status(&live).unwrap(), HookState::Installed, "no relay to repair with");
        assert!(api::hooks_install(&live).is_err());
        assert_eq!(std::fs::read_to_string(&paths.settings).unwrap(), before);
        drop(tmp);
    }

    #[test]
    fn api_mascot_set_get_and_refusal() {
        let (_tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let data = core.paths.data.clone();
        let live = Live::new(core, Arc::new(NoEmit));
        assert_eq!(api::get_mascot(&live).unwrap(), None);
        api::set_mascot(&live, Some("builtin:robot".into())).unwrap();
        assert_eq!(SettingsDto::load(&data).mascot.as_deref(), Some("builtin:robot"));
        assert_eq!(api::get_mascot(&live).unwrap().unwrap().kind, "sprite");
        // A refused value leaves the settings unchanged.
        assert!(api::set_mascot(&live, Some("Z:/no/such/file.png".into())).is_err());
        assert!(api::set_mascot(&live, Some("builtin:nope".into())).is_err());
        assert_eq!(live.lock().settings.mascot.as_deref(), Some("builtin:robot"));
        assert_eq!(SettingsDto::load(&data).mascot.as_deref(), Some("builtin:robot"));
        // Empty or blank clears it.
        api::set_mascot(&live, Some("  ".into())).unwrap();
        assert_eq!(live.lock().settings.mascot, None);
        api::set_mascot(&live, Some("builtin:robot".into())).unwrap();
        api::set_mascot(&live, None).unwrap();
        assert_eq!(SettingsDto::load(&data).mascot, None);
        assert_eq!(api::get_mascot(&live).unwrap(), None);
    }

    #[test]
    fn api_get_mascot_reports_an_unreadable_file() {
        let (_tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let live = Live::new(core, Arc::new(NoEmit));
        update_settings(&live, |s| s.mascot = Some("Z:/gone.png".into())).unwrap();
        assert!(api::get_mascot(&live).is_err());
    }

    #[test]
    fn api_set_code_roots_saves_and_returns_notices() {
        let (_tmp, core) = core_with(&[("P1", "a.md", "---\nname: a\ntype: user\n---\nx\n")]);
        let data = core.paths.data.clone();
        let live = Live::new(core, Arc::new(NoEmit));
        let code_dir = tempfile::tempdir().unwrap();
        let dir = |d: &str| {
            let p = code_dir.path().join(d);
            std::fs::create_dir_all(&p).unwrap();
            p.to_string_lossy().into_owned()
        };
        let (a, inner, b) = (dir("A"), dir("A/inner"), dir("B"));
        let missing = code_dir.path().join("missing").to_string_lossy().into_owned();
        let out = api::set_code_roots(
            &live,
            vec![a.clone(), inner, r"C:\".into(), b.clone(), missing.clone(), r"\\server\share\code".into()],
        )
        .unwrap();
        assert_eq!(out.roots, vec![a.clone(), b.clone()]);
        assert_eq!(out.notices.len(), 4, "{:?}", out.notices);
        assert!(out.notices.iter().any(|n| n.contains("inside")) && out.notices.iter().any(|n| n.contains("drive root")));
        assert!(out.notices.iter().any(|n| n.contains("not found") && n.contains(&missing)), "{:?}", out.notices);
        assert!(out.notices.iter().any(|n| n.contains("network share")), "{:?}", out.notices);
        assert_eq!(SettingsDto::load(&data).code_roots, out.roots);
        assert_eq!(live.lock().settings.code_roots, out.roots);
        let applied: Vec<String> = live.code.roots().iter().map(|p| p.to_string_lossy().into_owned()).collect();
        assert_eq!(applied, out.roots, "the code set uses the new roots");
        std::fs::remove_dir_all(&b).unwrap();
        let again = api::set_code_roots(&live, vec![a.clone(), b.clone()]).unwrap();
        assert_eq!((again.roots, again.notices.len()), (vec![a, b], 0), "a saved root that went away stays listed");
        assert_eq!(api::set_code_roots(&live, vec![]).unwrap().roots, Vec::<String>::new());
        assert!(live.code.roots().is_empty());
    }

    struct NoEmit;
    impl Emit for NoEmit {
        fn graph(&self, _: &GraphDto) {}
        fn event(&self, _: &MemEvent) {}
        fn brain(&self, _: bool) {}
        fn health(&self, _: &HealthDto) {}
        fn tree(&self, _: &TreeDto) {}
        fn tree_diff(&self, _: &TreeDiffDto) {}
        fn code(&self, _: &CodeEventDto) {}
    }

    fn recall_at(path: PathBuf, ts_ms: i64, tuid: &str) -> MemEvent {
        MemEvent { kind: MemEventKind::Recall, path: Some(path), session: Some("s1".into()), ts_ms, tool_use_id: Some(tuid.into()), detail: None }
    }

    #[test]
    fn graph_spine_follows_the_folder_tree_and_projects_carry_their_30_day_usage() {
        let (_tmp, mut core) = core_with(&[
            ("Alpha", "a.md", "---\nname: a\ntype: user\n---\nx\n"),
            ("Beta", "b.md", "---\nname: b\ntype: user\n---\nx\n"),
            ("Gamma", "c.md", "---\nname: c\ntype: user\n---\nx\n"),
        ]);
        let now = now_ms();
        let day = 86_400_000;
        let mem = |slug: &str, f: &str| core.paths.projects.join(slug).join("memory").join(f);
        let (a, b, c) = (mem("Alpha", "a.md"), mem("Beta", "b.md"), mem("Gamma", "c.md"));
        let mut evs = vec![
            recall_at(b.clone(), now - day, "b1"),
            recall_at(b.clone(), now - 2 * day, "b2"),
            // Gamma: lots of use, but older than 30 days.
            recall_at(c.clone(), now - 40 * day, "c1"),
            recall_at(c.clone(), now - 41 * day, "c2"),
            recall_at(c.clone(), now - 42 * day, "c3"),
            recall_at(a.clone(), now - 3 * day, "a1"),
        ];
        // A write counts too; the path spelling (case, slashes) does not matter.
        let spelled = PathBuf::from(b.to_string_lossy().to_uppercase().replace('\\', "/"));
        evs.push(MemEvent { kind: MemEventKind::Write, tool_use_id: Some("bw".into()), ..recall_at(spelled, now, "bw") });
        core.ingest(evs);
        let usage = project_usage(&core, &["Alpha".into(), "Beta".into(), "Gamma".into()], now);
        assert_eq!(usage.get("Beta").copied(), Some(3));
        assert_eq!(usage.get("Alpha").copied(), Some(1));
        assert_eq!(usage.get("Gamma").copied().unwrap_or(0), 0);
        let g = graph_dto(&core, now);
        assert_eq!(g.spine, vec!["Alpha".to_string(), "Beta".into(), "Gamma".into()], "folder-tree order");
        let use_of = |slug: &str| g.projects.iter().find(|p| p.slug == slug).unwrap().usage;
        assert_eq!((use_of("Alpha"), use_of("Beta"), use_of("Gamma")), (1, 3, 0));
        let json = serde_json::to_value(&g).unwrap();
        assert!(json.get("spine").is_some());
    }

    #[test]
    fn graph_lists_every_project_folder_as_a_tree() {
        let (tmp, mut core) = core_with(&[]);
        // Long-name form of the temp folder: a short 8.3 name (`RUNNER~1` on CI runners) is never what
        // Claude Code records as a cwd, and its `~` cannot be decoded back from a project slug.
        let long = std::fs::canonicalize(tmp.path()).unwrap();
        let long = PathBuf::from(long.to_string_lossy().trim_start_matches(r"\\?\").to_string());
        let work = long.join("work");
        let x = work.join("Root").join("A").join("X");
        let wt = x.join(".claude").join("worktrees").join("w1");
        let y = work.join("Root").join("A").join("Y");
        for d in [&x, &wt, &y] {
            std::fs::create_dir_all(d).unwrap();
        }
        let slug = |p: &Path| memcore_core::faces::project_slug(&p.to_string_lossy());
        let projects = core.paths.projects.clone();
        let put = |dir: &Path, file: &str, text: &str| {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(file), text).unwrap();
        };
        // X: a memory, no transcript (decoded from the disk); its worktree: a memory and a session; Y: a session
        put(&projects.join(slug(&x)).join("memory"), "a.md", "---\nname: a\ntype: user\n---\nx\n");
        put(&projects.join(slug(&wt)).join("memory"), "b.md", "---\nname: b\ntype: user\n---\nx\n");
        let cwd = |p: &Path| format!("{{\"cwd\":{}}}\n", serde_json::to_string(&p.to_string_lossy()).unwrap());
        put(&projects.join(slug(&wt)), "s.jsonl", &cwd(&wt));
        put(&projects.join(slug(&y)), "s.jsonl", &cwd(&y));
        std::fs::create_dir_all(projects.join("D--Empty-Shell")).unwrap();
        core.cache = crate::live::MemCache::load(&projects);
        let g = graph_dto(&core, now_ms());
        assert_eq!(g.projects.len(), 2, "X (worktree merged) and Y; the empty shell is hidden");
        let px = g.projects.iter().find(|p| p.slug == slug(&x)).unwrap();
        assert_eq!((px.count, px.sessions, px.aliases.clone()), (2, 1, vec![slug(&wt)]));
        assert_eq!(px.label, "X");
        assert!(px.path.to_lowercase().ends_with(r"root\a\x"), "{}", px.path);
        let py = g.projects.iter().find(|p| p.slug == slug(&y)).unwrap();
        assert_eq!((py.count, py.sessions), (0, 1));
        assert!(g.nodes.iter().filter(|n| n.name == "b").all(|n| n.project == slug(&x)), "worktree memories belong to X");
        assert_eq!(g.folders[px.node].project.as_deref(), Some(slug(&x).as_str()));
        assert_eq!(g.spine, g.projects.iter().map(|p| p.slug.clone()).collect::<Vec<_>>());
        let parent = g.folders[px.node].parent;
        assert!(parent >= 0 && g.folders[parent as usize].label.ends_with('A'), "{:?}", g.folders);
        // code activity on a file goes to the deepest project folder holding it
        assert_eq!(project_of_file(&core, &wt.join("src").join("main.rs").to_string_lossy()), Some(slug(&x)));
        assert_eq!(project_of_file(&core, &y.join("a.txt").to_string_lossy()), Some(slug(&y)));
        assert_eq!(project_of_file(&core, r"Q:\nowhere\a.txt"), None);
        let json = serde_json::to_value(&g).unwrap();
        assert!(json["projects"][0].get("lastSession").is_some() && json.get("folders").is_some());
    }

    #[test]
    fn defaults_have_no_root_and_no_mascot() {
        let d = SettingsDto::default();
        assert!(d.code_roots.is_empty());
        assert!(d.mascot.is_none());
        assert!(d.code_root.is_none());
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("settings.json"), "{\"shortcut\":\"Ctrl+Alt+K\"}").unwrap();
        let s = SettingsDto::load(tmp.path());
        assert!(s.code_roots.is_empty() && s.mascot.is_none(), "old file: no root, no mascot");
    }

    #[test]
    fn old_code_root_migrates() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("settings.json"), "{\"codeRoot\":\"E:\\\\Code\"}").unwrap();
        let s = SettingsDto::load(tmp.path());
        assert_eq!(s.code_roots, vec![r"E:\Code".to_string()]);
        s.save(tmp.path()).unwrap();
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(tmp.path().join("settings.json")).unwrap()).unwrap();
        assert_eq!(json["codeRoots"][0], r"E:\Code");
        assert!(json.get("codeRoot").is_none(), "codeRoot is never written");
        assert_eq!(SettingsDto::load(tmp.path()), s);
        // A blank old root migrates to nothing; an existing list wins over the old key.
        std::fs::write(tmp.path().join("settings.json"), "{\"codeRoot\":\"  \"}").unwrap();
        assert!(SettingsDto::load(tmp.path()).code_roots.is_empty());
        std::fs::write(tmp.path().join("settings.json"), "{\"codeRoot\":\"E:\\\\A\",\"codeRoots\":[\"F:\\\\B\"]}").unwrap();
        assert_eq!(SettingsDto::load(tmp.path()).code_roots, vec![r"F:\B".to_string()]);
    }
}
