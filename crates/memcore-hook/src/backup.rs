//! "Undo what the AI did": keeps the version of a file from before an AI changes it, and what the file was right after.
//!
//! The copy is made here, in the relay, because `PreToolUse` is answered before the write happens: the app, told
//! afterwards, would race with it. Off unless `<data>/undo/on` exists (one look at the disk when off). Nothing is ever
//! printed, and the AI waits `BUDGET` at most.
//!
//! On disk, below `<data>/undo/`:
//! - `on`: the switch;
//! - `sessions/<session key>/session.json`, then for each file `<file key>.v0` (how it was before the session touched it),
//!   `<file key>.after` (its fingerprint after the last write of the AI) and `<file key>.mixed` (something else changed it
//!   between two writes of the AI);
//! - `restores/<id>.v0`: what a click on "Put back" replaced (written by the app);
//! - `used`: the space taken, as counted at the last cleaning, then one number per copy;
//! - `old-*`: being deleted.
//!
//! Only the first version per session is kept: it is what "undo the session" needs, a copy per edit would cost a write on
//! each of them, and a long list of versions is no help to someone who cannot read code. What a restore replaces is
//! always saved, so the last version of the AI is never lost either.

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The longest an AI waits for a copy.
pub const BUDGET: Duration = Duration::from_millis(200);
/// Largest file looked at to know whether it changed, and largest one replaced by a restore.
pub const LOOK_MAX: u64 = 50 << 20;
const DAY_MS: i64 = 86_400_000;
const SWEEP_EVERY_MS: i64 = DAY_MS / 4;
const TMP_KEPT_MS: i64 = DAY_MS / 24;
/// Same list as `memcore_core::events::WRITE_TOOLS`.
const WRITE_TOOLS: [&str; 5] = ["Write", "Edit", "MultiEdit", "NotebookEdit", "apply_patch"];
const MAX_PATCH_FILES: usize = 100;
/// Fingerprint of a file that is not there.
pub const MISSING: &str = "missing";

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Largest file copied.
    pub file: u64,
    /// Space for all the copies.
    pub total: u64,
    /// Files followed per session.
    pub files: usize,
    /// How long a session is kept after its last write.
    pub age_ms: i64,
}

pub const LIMITS: Limits = Limits { file: 5 << 20, total: 300 << 20, files: 500, age_ms: 14 * DAY_MS };

/// Why there is no copy: secret | ai_data | place | link | offline | too_big | unreadable | late | full
pub type Why = &'static str;

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn fingerprint(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn norm(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/").to_lowercase()
}

/// Name of a session on disk: ids may hold any character.
pub fn session_key(session: &str) -> String {
    hex(&Sha256::digest(session.as_bytes())[..16])
}

pub fn file_key(real: &Path) -> String {
    hex(&Sha256::digest(norm(real).as_bytes())[..16])
}

/// What the app gives back to name a session or a file.
pub fn is_key(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// ---------------------------------------------------------------- what is never copied

const SECRET_EXT: [&str; 25] = [
    "pem", "key", "p12", "pfx", "ppk", "pvk", "p8", "p7b", "crt", "cer", "der", "jks", "keystore", "keytab", "kdb", "kdbx", "gpg",
    "asc", "pgp", "age", "ovpn", "snk", "env", "tfvars", "tfstate",
];
const SECRET_NAMES: [&str; 19] = [
    ".npmrc", ".pypirc", ".netrc", "_netrc", ".git-credentials", ".pgpass", ".my.cnf", ".dockercfg", ".htpasswd", ".vault-token",
    ".terraformrc", ".boto", ".s3cfg", "auth.json", "token.json", "tokens.json", "token", "wallet.dat", "local.settings.json",
];
const SECRET_DIRS: [&str; 13] = [
    ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker", ".gcloud", "gcloud", ".password-store", ".secrets", "secrets", "credentials",
    "private-keys",
];
const SECRET_WORDS: [&str; 9] =
    ["credential", "secret", "password", "passwd", "apikey", "api_key", "api-key", "service-account", "service_account"];
/// Kinds of files whose name is about what they hold; `password-form.tsx` is only code.
const DATA_EXT: [&str; 17] = [
    "", "json", "yml", "yaml", "toml", "ini", "txt", "cfg", "conf", "config", "xml", "properties", "csv", "tsv", "md", "docx", "xlsx",
];

/// Decided on the name alone: such a file is never even opened.
pub fn is_secret_name(path: &Path) -> bool {
    let full = norm(path);
    let mut parts: Vec<&str> = full.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    parts.iter().any(|d| SECRET_DIRS.contains(d))
        || name.starts_with(".env")
        || SECRET_NAMES.contains(&name)
        || SECRET_EXT.contains(&ext)
        || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].iter().any(|k| name.starts_with(k))
        || (DATA_EXT.contains(&ext) || stem.is_empty()) && SECRET_WORDS.iter().any(|w| name.contains(w))
}

/// A private key pasted in an ordinary file.
fn holds_private_key(data: &[u8]) -> bool {
    const BEGIN: &[u8] = b"-----BEGIN ";
    let mut at = 0;
    while let Some(dash) = data[at..].iter().position(|b| *b == b'-') {
        let rest = &data[at + dash..];
        if rest.starts_with(BEGIN) {
            let line = &rest[..rest.len().min(80)];
            if line.windows(11).any(|w| w == b"PRIVATE KEY") {
                return true;
            }
        }
        at += dash + 1;
    }
    false
}

/// Folders of the AIs themselves (memories, settings, sessions): never copied, never written.
fn is_ai_data(path: &Path) -> bool {
    let Some(home) = env_dir("USERPROFILE").or_else(|| env_dir("HOME")) else { return false };
    let (home, p) = (norm(&home), norm(path));
    p.strip_prefix(home.trim_end_matches('/'))
        .and_then(|r| r.strip_prefix('/'))
        .is_some_and(|r| [".claude/", ".claude.json", ".codex/", ".gemini/"].iter().any(|d| r.starts_with(d)))
}

fn refused_name(path: &Path) -> Option<Why> {
    if is_secret_name(path) {
        return Some("secret");
    }
    if is_ai_data(path) {
        return Some("ai_data");
    }
    let inside = data_dir().is_some_and(|d| norm(path).starts_with(&format!("{}/", norm(&d).trim_end_matches('/'))));
    (inside || path.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))).then_some("place")
}

// ---------------------------------------------------------------- places

fn env_dir(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Same rule as the app (`live::Paths::from_env`).
pub fn data_dir() -> Option<PathBuf> {
    env_dir("AIINTERACT_DATA").or_else(|| {
        env_dir("LOCALAPPDATA")
            .or_else(|| env_dir("USERPROFILE").or_else(|| env_dir("HOME")).map(|h| h.join("AppData").join("Local")))
            .map(|d| d.join("AI-Interact"))
    })
}

#[cfg(windows)]
mod win {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain([0]).collect()
    }

    /// Fixed or removable; a mapped network drive is not.
    pub fn drive_is_local(d: u8) -> bool {
        let root = wide(format!("{}:\\", d as char).as_ref());
        // SAFETY: a valid NUL-terminated UTF-16 string that outlives the call.
        matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3)
    }

    /// Renames without ever replacing: false when the name is taken.
    pub fn move_new(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<bool> {
        let (a, b) = (wide(from.as_os_str()), wide(to.as_os_str()));
        // SAFETY: two valid NUL-terminated UTF-16 strings that outlive the call.
        if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 0) } != 0 {
            return Ok(true);
        }
        let e = std::io::Error::last_os_error();
        if matches!(e.raw_os_error(), Some(80 | 183)) { Ok(false) } else { Err(e) }
    }
}

#[cfg(not(windows))]
mod win {
    pub fn move_new(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<bool> {
        match std::fs::hard_link(from, to) {
            Ok(()) => std::fs::remove_file(from).map(|()| true),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e),
        }
    }
}

/// A plain path on a disk of this PC. Decided on the text and the kind of drive: a network path is never touched.
#[cfg(windows)]
fn on_local_disk(p: &Path) -> bool {
    use std::path::Prefix;
    let mut parts = p.components();
    matches!(parts.next(), Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(d) if win::drive_is_local(d)))
        && matches!(parts.next(), Some(Component::RootDir))
        && parts.all(|c| matches!(c, Component::Normal(n) if !n.to_string_lossy().contains(':')))
}

#[cfg(not(windows))]
fn on_local_disk(p: &Path) -> bool {
    p.is_absolute()
}

/// `\\?\D:\x` as people write it; other special forms stay, and are refused.
fn plain(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p,
    }
}

/// The path as given, made absolute, without touching the disk.
fn absolute(raw: &str, cwd: &str) -> Result<PathBuf, Why> {
    let special = |s: &str| s.starts_with(r"\\") || s.starts_with("//") || s.contains('\0');
    if raw.trim().is_empty() || special(raw) || special(cwd) {
        return Err("place");
    }
    let p = Path::new(raw);
    let full = if p.is_absolute() { p.to_path_buf() } else { Path::new(cwd).join(p) };
    if !full.is_absolute() {
        return Err("place");
    }
    std::path::absolute(&full).ok().filter(|p| on_local_disk(p)).ok_or("place")
}

/// Links among the folders of the path (junctions included) must stay on the disks of this PC.
fn links_stay_local(p: &Path, depth: usize) -> Result<(), Why> {
    if depth > 8 {
        return Err("link");
    }
    let mut dirs: Vec<&Path> = p.ancestors().skip(1).collect();
    dirs.reverse();
    for dir in dirs {
        match fs::symlink_metadata(dir) {
            Ok(m) if m.file_type().is_symlink() => {
                let to = plain(fs::read_link(dir).map_err(|_| "link")?);
                let to = dir.parent().map(|d| d.join(&to)).unwrap_or(to);
                let to = std::path::absolute(to).map_err(|_| "link")?;
                if !on_local_disk(&to) {
                    return Err("link");
                }
                links_stay_local(&to.join("x"), depth + 1)?;
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err("unreadable"),
        }
    }
    Ok(())
}

/// Where the file really is, whether it exists or not. A file that is itself a link is refused; the folders above are
/// resolved, and the rules apply to the real place too. The error carries the path to show.
pub fn locate(raw: &str, cwd: &str) -> Result<PathBuf, (PathBuf, Why)> {
    let given = absolute(raw, cwd).map_err(|w| (PathBuf::from(raw), w))?;
    let real = resolve(&given).map_err(|w| (given.clone(), w))?;
    Ok(real)
}

fn resolve(given: &Path) -> Result<PathBuf, Why> {
    if let Some(why) = refused_name(given) {
        return Err(why);
    }
    links_stay_local(given, 0)?;
    let exists = match fs::symlink_metadata(given) {
        Ok(m) if m.file_type().is_symlink() => return Err("link"),
        Ok(m) if !m.is_file() => return Err("place"),
        Ok(_) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(_) => return Err("unreadable"),
    };
    let real = if exists {
        fs::canonicalize(given).map_err(|_| "unreadable")?
    } else {
        let base = given.ancestors().skip(1).find(|a| fs::symlink_metadata(a).is_ok()).ok_or("place")?;
        let rest = given.strip_prefix(base).map_err(|_| "place")?;
        fs::canonicalize(base).map_err(|_| "unreadable")?.join(rest)
    };
    let real = plain(real);
    if !on_local_disk(&real) {
        return Err("place");
    }
    refused_name(&real).map_or(Ok(real), Err)
}

/// The whole file; `None` when it is not there. The file itself is opened, never what a link points to.
pub fn read_file(path: &Path, max: u64, deadline: Option<Instant>) -> Result<Option<Vec<u8>>, Why> {
    let mut open = OpenOptions::new();
    open.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        open.custom_flags(0x0020_0000);   // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let mut f = match open.open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("unreadable"),
    };
    let meta = f.metadata().map_err(|_| "unreadable")?;
    if meta.file_type().is_symlink() {
        return Err("link");
    }
    if !meta.is_file() {
        return Err("place");
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Kept in the cloud (offline, recall on open, recall on data access): reading it would download it.
        if meta.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0 {
            return Err("offline");
        }
    }
    if meta.len() > max {
        return Err("too_big");
    }
    let mut data = Vec::with_capacity(meta.len() as usize + 1);
    loop {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Err("late");
        }
        let n = (&mut f).take(1 << 20).read_to_end(&mut data).map_err(|_| "unreadable")?;
        if data.len() as u64 > max {
            return Err("too_big");
        }
        if n == 0 {
            return Ok(Some(data));
        }
    }
}

/// Fingerprint of the file as it is now.
pub fn fingerprint_of(path: &Path, deadline: Option<Instant>) -> Result<String, Why> {
    Ok(read_file(path, LOOK_MAX, deadline)?.map_or(MISSING.into(), |d| fingerprint(&d)))
}

// ---------------------------------------------------------------- the store

/// How a file was before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Before {
    /// `size` bytes with this fingerprint follow the header.
    Copied { size: u64, sha256: String },
    /// There was no file.
    Created,
    /// No copy, and why.
    Skipped(String),
}

impl Before {
    /// `None` without a copy.
    pub fn fingerprint(&self) -> Option<&str> {
        match self {
            Before::Copied { sha256, .. } => Some(sha256),
            Before::Created => Some(MISSING),
            Before::Skipped(_) => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Record {
    pub path: PathBuf,
    pub before: Before,
    pub ts_ms: i64,
    /// The header, for the fields only the app knows.
    pub head: Map<String, Value>,
}

/// One line of JSON, then the content.
pub fn head(path: &Path, before: &Before, ts_ms: i64) -> Map<String, Value> {
    let mut h = Map::new();
    h.insert("v".into(), 1.into());
    h.insert("path".into(), path.to_string_lossy().into());
    h.insert("tsMs".into(), ts_ms.into());
    match before {
        Before::Copied { size, sha256 } => {
            h.insert("kind".into(), "copied".into());
            h.insert("size".into(), (*size).into());
            h.insert("sha256".into(), sha256.as_str().into());
        }
        Before::Created => {
            h.insert("kind".into(), "created".into());
        }
        Before::Skipped(why) => {
            h.insert("kind".into(), "skipped".into());
            h.insert("why".into(), why.as_str().into());
        }
    }
    h
}

fn parse_head(line: &[u8]) -> Option<Record> {
    let head: Map<String, Value> = serde_json::from_slice(line).ok()?;
    let s = |k: &str| head.get(k).and_then(Value::as_str).map(String::from);
    let before = match s("kind")?.as_str() {
        "copied" => Before::Copied { size: head.get("size")?.as_u64()?, sha256: s("sha256")? },
        "created" => Before::Created,
        "skipped" => Before::Skipped(s("why")?),
        _ => return None,
    };
    Some(Record { path: PathBuf::from(s("path")?), before, ts_ms: head.get("tsMs")?.as_i64()?, head })
}

/// The header alone.
pub fn read_head(file: &Path) -> Option<Record> {
    let mut line = Vec::new();
    BufReader::new(File::open(file).ok()?.take(256 << 10)).read_until(b'\n', &mut line).ok()?;
    parse_head(&line)
}

/// The header and the content, checked: `None` for a damaged or cut copy.
pub fn read_record(file: &Path) -> Option<(Record, Vec<u8>)> {
    let mut data = fs::read(file).ok()?;
    let line = data.iter().position(|b| *b == b'\n')?;
    let rec = parse_head(&data[..line])?;
    data.drain(..=line);
    let good = match &rec.before {
        Before::Copied { size, sha256 } => data.len() as u64 == *size && fingerprint(&data) == *sha256,
        _ => data.is_empty(),
    };
    good.then_some((rec, data))
}

/// What the AI last wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct After {
    pub fingerprint: String,
    pub ts_ms: i64,
}

#[derive(Debug, Clone)]
pub struct Store {
    pub dir: PathBuf,
}

/// Space taken by one session, or by one replaced version.
struct Item {
    path: PathBuf,
    bytes: u64,
    last_ms: i64,
}

fn mtime_ms(m: &fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Store {
    pub fn at(data: &Path) -> Store {
        Store { dir: data.join("undo") }
    }

    pub fn is_on(&self) -> bool {
        fs::symlink_metadata(self.dir.join("on")).is_ok_and(|m| m.is_file())
    }

    pub fn set_on(&self, on: bool) -> io::Result<()> {
        let mark = self.dir.join("on");
        if on {
            fs::create_dir_all(&self.dir)?;
            return fs::write(mark, b"");
        }
        match fs::remove_file(mark) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    pub fn sessions(&self) -> PathBuf {
        self.dir.join("sessions")
    }

    pub fn restores(&self) -> PathBuf {
        self.dir.join("restores")
    }

    pub fn v0(&self, session: &str, file: &str) -> PathBuf {
        self.sessions().join(session).join(format!("{file}.v0"))
    }

    fn after_path(&self, session: &str, file: &str) -> PathBuf {
        self.sessions().join(session).join(format!("{file}.after"))
    }

    fn mixed_path(&self, session: &str, file: &str) -> PathBuf {
        self.sessions().join(session).join(format!("{file}.mixed"))
    }

    pub fn after(&self, session: &str, file: &str) -> Option<After> {
        let v: Value = serde_json::from_slice(&fs::read(self.after_path(session, file)).ok()?).ok()?;
        Some(After { fingerprint: v["fp"].as_str()?.into(), ts_ms: v["tsMs"].as_i64()? })
    }

    pub fn set_after(&self, session: &str, file: &str, after: &After) -> io::Result<()> {
        let body = json!({"fp": after.fingerprint, "tsMs": after.ts_ms}).to_string();
        self.write(&self.after_path(session, file), &[body.as_bytes()], true).map(|_| ())
    }

    /// Something else than the AI changed the file between two of its writes.
    pub fn is_mixed(&self, session: &str, file: &str) -> bool {
        self.mixed_path(session, file).exists()
    }

    pub fn set_mixed(&self, session: &str, file: &str, mixed: bool) {
        let p = self.mixed_path(session, file);
        let _ = if mixed { fs::write(p, b"") } else { fs::remove_file(p) };
    }

    /// Writes a file under its final name only once it is complete; false when `replace` is not wanted and the name is taken.
    pub fn write(&self, to: &Path, parts: &[&[u8]], replace: bool) -> io::Result<bool> {
        static N: AtomicU32 = AtomicU32::new(0);
        let tmp = to.with_extension(format!("{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let done = (|| {
            let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            for p in parts {
                f.write_all(p)?;
            }
            drop(f);
            if replace { fs::rename(&tmp, to).map(|()| true) } else { win::move_new(&tmp, to) }
        })();
        if !matches!(done, Ok(true)) {
            let _ = fs::remove_file(&tmp);
        }
        done
    }

    /// Publishes a record that nobody published before.
    pub fn write_record(&self, to: &Path, head: &Map<String, Value>, content: &[u8]) -> io::Result<bool> {
        let line = serde_json::to_vec(head)?;
        let new = self.write(to, &[&line, b"\n", content], false)?;
        if new {
            self.add_used((line.len() + 1 + content.len()) as u64);
        }
        Ok(new)
    }

    // ---- space

    /// (time of the last cleaning, space counted since).
    fn used(&self) -> Option<(i64, u64)> {
        let b = fs::read(self.dir.join("used")).ok()?;
        let mut n = b.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap_or_default()));
        let at = n.next()? as i64;
        Some((at, n.fold(0, u64::saturating_add)))
    }

    /// One short append: two relays at once both count.
    fn add_used(&self, bytes: u64) {
        if let Ok(mut f) = OpenOptions::new().append(true).open(self.dir.join("used")) {
            let _ = f.write_all(&bytes.to_le_bytes());
        }
    }

    fn items(&self) -> Vec<Item> {
        let mut out = Vec::new();
        for e in fs::read_dir(self.sessions()).into_iter().flatten().flatten() {
            let mut it = Item { path: e.path(), bytes: 0, last_ms: 0 };
            for f in fs::read_dir(e.path()).into_iter().flatten().flatten() {
                let Ok(m) = f.metadata() else { continue };
                it.bytes += m.len();
                it.last_ms = it.last_ms.max(mtime_ms(&m));
            }
            if it.last_ms == 0 {
                it.last_ms = e.metadata().map_or(0, |m| mtime_ms(&m));   // just created, still empty
            }
            out.push(it);
        }
        for e in fs::read_dir(self.restores()).into_iter().flatten().flatten() {
            if let Ok(m) = e.metadata() {
                out.push(Item { path: e.path(), bytes: m.len(), last_ms: mtime_ms(&m) });
            }
        }
        out
    }

    /// Space taken now, counted on the disk.
    pub fn bytes(&self) -> u64 {
        self.items().iter().map(|i| i.bytes).sum()
    }

    /// Out of sight in one step, deleted afterwards: a cleaning cut short leaves no half session.
    fn retire(&self, path: &Path) -> bool {
        static N: AtomicU32 = AtomicU32::new(0);
        let old = self.dir.join(format!("old-{}-{}-{}", now_ms(), std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        fs::rename(path, old).is_ok()
    }

    fn purge(&self) {
        for e in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with("old-") {
                let _ = if e.path().is_dir() { fs::remove_dir_all(e.path()) } else { fs::remove_file(e.path()) };
            }
        }
    }

    /// Removes what is too old, then, when `need` more bytes do not fit, the oldest sessions. A session that wrote within
    /// a day is never removed for space: its next copy would pass for the first version. New copies are refused instead.
    pub fn sweep(&self, limits: &Limits, need: u64, now: i64) {
        if !self.dir.is_dir() {
            return;
        }
        let mut items = self.items();
        items.sort_by_key(|i| i.last_ms);
        let mut total: u64 = items.iter().map(|i| i.bytes).sum();
        let mut crowded = total.saturating_add(need) > limits.total;
        for i in &items {
            let age = now - i.last_ms;
            if age > limits.age_ms || (crowded && age > DAY_MS) {
                if self.retire(&i.path) {
                    total -= i.bytes;
                    crowded = total.saturating_add(need) > limits.total / 10 * 8;   // some room, not one byte
                }
            } else if i.path.is_dir() {
                for f in fs::read_dir(&i.path).into_iter().flatten().flatten() {   // left by a relay that was stopped
                    if f.path().extension().is_some_and(|x| x == "tmp") && f.metadata().is_ok_and(|m| now - mtime_ms(&m) > TMP_KEPT_MS) {
                        let _ = fs::remove_file(f.path());
                    }
                }
            }
        }
        let count = [(now as u64).to_le_bytes(), total.to_le_bytes()].concat();
        let _ = self.write(&self.dir.join("used"), &[&count], true);
        self.purge();
    }

    /// Every copy; the switch stays as it is.
    pub fn clear(&self) -> io::Result<()> {
        for p in [self.sessions(), self.restores(), self.dir.join("used")] {
            if fs::symlink_metadata(&p).is_ok() && !self.retire(&p) {
                return Err(io::Error::other("a copy is in use"));
            }
        }
        self.purge();
        Ok(())
    }

    /// Room for `need` more bytes, after a cleaning if there is not.
    fn has_room(&self, limits: &Limits, need: u64, now: i64) -> bool {
        let fits = |s: &Store| s.used().is_some_and(|(at, n)| now - at < SWEEP_EVERY_MS && n.saturating_add(need) <= limits.total);
        fits(self) || {
            self.sweep(limits, need, now);
            fits(self)
        }
    }
}

// ---------------------------------------------------------------- what the hook says

/// Files named by a patch (`*** Update File: x`); its other lines are not looked at.
fn patch_files(patch: &str) -> Vec<String> {
    const MARKS: [&str; 4] = ["*** Add File: ", "*** Update File: ", "*** Delete File: ", "*** Move to: "];
    patch
        .lines()
        .filter_map(|l| MARKS.iter().find_map(|m| l.strip_prefix(m)))
        .map(|p| p.trim().to_string())
        .take(MAX_PATCH_FILES)
        .collect()
}

fn targets(tool: &str, input: &Value) -> Vec<String> {
    if tool == "apply_patch" {
        let text = input.as_str().or_else(|| {
            input.as_object()?.values().filter_map(Value::as_str).find(|s| s.contains("*** Begin Patch"))
        });
        return text.map(patch_files).unwrap_or_default();
    }
    ["file_path", "notebook_path", "path"].iter().find_map(|k| input.get(k)?.as_str()).map(|s| vec![s.to_string()]).unwrap_or_default()
}

/// One hook event; `agent` as given with `--agent`.
pub fn note(store: &Store, event: &Value, agent: Option<&str>, limits: &Limits, deadline: Option<Instant>) {
    let s = |k: &str| event.get(k).and_then(Value::as_str).unwrap_or("");
    let before = match s("hook_event_name") {
        "PreToolUse" => true,
        "PostToolUse" => false,
        _ => return,
    };
    let (tool, id, cwd) = (s("tool_name"), s("session_id"), s("cwd"));
    if !WRITE_TOOLS.contains(&tool) || id.is_empty() || id.len() > 512 {
        return;
    }
    let name = agent.map_or(id.to_string(), |a| format!("{a}:{id}"));   // the key of the session in the app
    let one = One { store, name: &name, key: session_key(&name), cwd, limits, deadline, now: now_ms() };
    for raw in event.get("tool_input").map(|i| targets(tool, i)).unwrap_or_default() {
        let _ = if before { one.before(&raw) } else { one.after(&raw) };
    }
}

/// One session, one event.
struct One<'a> {
    store: &'a Store,
    name: &'a str,
    key: String,
    cwd: &'a str,
    limits: &'a Limits,
    deadline: Option<Instant>,
    now: i64,
}

impl One<'_> {
    fn publish(&self, path: &Path, before: Before, content: &[u8]) -> io::Result<()> {
        let dir = self.store.sessions().join(&self.key);
        fs::create_dir_all(&dir)?;
        let info = dir.join("session.json");
        if !info.exists() {
            let body = json!({"session": self.name, "folder": self.cwd, "tsMs": self.now}).to_string();
            self.store.write(&info, &[body.as_bytes()], false)?;
        }
        let known = fs::read_dir(&dir)?.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "v0")).count();
        if known >= self.limits.files {
            return fs::write(dir.join("more"), b"");   // the page says that some files are not followed
        }
        self.store.write_record(&self.store.v0(&self.key, &file_key(path)), &head(path, &before, self.now), content).map(|_| ())
    }

    fn before(&self, raw: &str) -> io::Result<()> {
        let path = match locate(raw, self.cwd) {
            Ok(p) => p,
            Err((shown, why)) => return self.skip(&shown, why),
        };
        let file = file_key(&path);
        if let Some(rec) = read_head(&self.store.v0(&self.key, &file)) {
            // Known already: only see whether someone else wrote since the last write of the AI.
            let last = self.store.after(&self.key, &file).map(|a| a.fingerprint).or(rec.before.fingerprint().map(String::from));
            if let (Some(last), Ok(now)) = (last, fingerprint_of(&path, self.deadline)) {
                if last != now {
                    self.store.set_mixed(&self.key, &file, true);
                }
            }
            return Ok(());
        }
        match read_file(&path, self.limits.file, self.deadline) {
            Ok(None) => self.publish(&path, Before::Created, b""),
            Ok(Some(data)) if holds_private_key(&data) => self.skip(&path, "secret"),
            Ok(Some(data)) if !self.store.has_room(self.limits, data.len() as u64, self.now) => self.skip(&path, "full"),
            Ok(Some(data)) => self.publish(&path, Before::Copied { size: data.len() as u64, sha256: fingerprint(&data) }, &data),
            Err(why) => self.skip(&path, why),
        }
    }

    /// Said in the list, never copied.
    fn skip(&self, path: &Path, why: Why) -> io::Result<()> {
        if self.store.v0(&self.key, &file_key(path)).exists() {
            return Ok(());
        }
        self.publish(path, Before::Skipped(why.into()), b"")
    }

    fn after(&self, raw: &str) -> io::Result<()> {
        let path = match locate(raw, self.cwd) {
            Ok(p) => p,
            Err((shown, why)) => return self.skip(&shown, why),
        };
        let file = file_key(&path);
        match read_head(&self.store.v0(&self.key, &file)).map(|r| r.before) {
            None => self.skip(&path, "late"),   // the write came first (budget spent, or switched on in between)
            Some(Before::Skipped(_)) => Ok(()),
            Some(_) => {
                let fingerprint = fingerprint_of(&path, self.deadline).unwrap_or_else(|why| format!("? {why}"));
                self.store.set_after(&self.key, &file, &After { fingerprint, ts_ms: self.now })
            }
        }
    }
}

/// The only call of the relay. Gives back the hand after `BUDGET` at most, whatever the disk does; the process then ends, and
/// a copy that is not complete has no name yet, so it is never taken for one.
pub fn keep(raw: &[u8]) {
    let Some(store) = data_dir().map(|d| Store::at(&d)).filter(Store::is_on) else { return };
    let mut args = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned());
    let agent = match (args.next().as_deref(), args.next()) {
        (Some("--agent"), Some(a)) if crate::filter::is_agent(&a) => Some(a),
        (Some("--agent"), a) if a.as_deref() != Some("claude") => return,   // sends nothing either
        _ => None,
    };
    std::panic::set_hook(Box::new(|_| {}));   // silent, whatever happens
    let deadline = Instant::now() + BUDGET;
    let raw = raw.to_vec();
    let (done, wait) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        if let Ok(event) = serde_json::from_slice(&raw) {
            note(&store, &event, agent.as_deref(), &LIMITS, Some(deadline));
        }
        drop(done);
    });
    let _ = wait.recv_timeout(BUDGET);
}
