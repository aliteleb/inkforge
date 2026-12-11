//! Where boards and settings live: %LOCALAPPDATA%\InkForge.
//!
//! boards\<id>.json   a board (the original's board JSON), with <id>.json.bak
//! thumbs\<id>.jpg    its small picture for the boards page
//! index.json         names and dates of all boards, so the page opens fast
//! settings.json      the app's settings

use crate::board::model::{Board, now_ms};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub fn dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("InkForge")
}

fn boards_dir() -> PathBuf {
    dir().join("boards")
}
fn thumbs_dir() -> PathBuf {
    dir().join("thumbs")
}
pub fn board_path(id: &str) -> PathBuf {
    boards_dir().join(format!("{}.json", safe(id)))
}
pub fn thumb_path(id: &str) -> PathBuf {
    thumbs_dir().join(format!("{}.jpg", safe(id)))
}

/// Ids come from files too: keep them to plain characters.
fn safe(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect()
}

/// Writes through a temporary file, so a crash never leaves half a file;
/// the old one is kept as .bak when `bak`.
pub fn write_atomic(path: &Path, data: &[u8], bak: bool) -> std::io::Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    if bak && path.exists() {
        let _ = std::fs::copy(path, path.with_extension("json.bak"));
    }
    std::fs::rename(&tmp, path)
}

// ---------------------------------------------------------------- index

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub updated: i64,
}

static INDEX: Mutex<Option<Vec<Entry>>> = Mutex::new(None);

fn index_path() -> PathBuf {
    dir().join("index.json")
}

fn load_index() -> Vec<Entry> {
    if let Ok(t) = std::fs::read_to_string(index_path())
        && let Ok(v) = serde_json::from_str::<Vec<Entry>>(&t)
    {
        // Boards copied in by hand (or lost from the index) still show.
        let mut v: Vec<Entry> = v.into_iter().filter(|e| board_path(&e.id).exists()).collect();
        if let Ok(rd) = std::fs::read_dir(boards_dir()) {
            for f in rd.flatten() {
                let p = f.path();
                if p.extension().is_some_and(|e| e == "json")
                    && let Some(id) = p.file_stem().map(|s| s.to_string_lossy().to_string())
                    && !v.iter().any(|e| e.id == id)
                    && let Some(e) = entry_from_file(&p)
                {
                    v.push(e);
                }
            }
        }
        return v;
    }
    rebuild_index()
}

fn entry_from_file(p: &Path) -> Option<Entry> {
    let t = std::fs::read_to_string(p).ok()?;
    let b = Board::from_json(&t).ok()?;
    let id = p.file_stem()?.to_string_lossy().to_string();
    Some(Entry { id, name: b.name, created: b.created, updated: b.updated })
}

fn rebuild_index() -> Vec<Entry> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(boards_dir()) {
        for f in rd.flatten() {
            let p = f.path();
            if p.extension().is_some_and(|e| e == "json")
                && let Some(e) = entry_from_file(&p)
            {
                out.push(e);
            }
        }
    }
    out
}

fn with_index<R>(f: impl FnOnce(&mut Vec<Entry>) -> R) -> R {
    let mut g = INDEX.lock().unwrap();
    if g.is_none() {
        *g = Some(load_index());
    }
    f(g.as_mut().unwrap())
}

fn save_index(v: &[Entry]) {
    if let Ok(t) = serde_json::to_string(v) {
        let _ = write_atomic(&index_path(), t.as_bytes(), false);
    }
}

/// All boards, newest first.
pub fn list() -> Vec<Entry> {
    let mut v = with_index(|v| v.clone());
    v.sort_by(|a, b| b.updated.cmp(&a.updated));
    v
}

// ---------------------------------------------------------------- boards

pub fn load(id: &str) -> Result<Board, String> {
    let p = board_path(id);
    let text = std::fs::read_to_string(&p).map_err(|e| e.to_string());
    match text.and_then(|t| Board::from_json(&t)) {
        Ok(mut b) => {
            b.id = id.to_string();
            Ok(b)
        }
        // A broken file: the copy from the save before.
        Err(e) => {
            crate::log::warn(&format!("board {id}: {e}; trying the backup"));
            let t = std::fs::read_to_string(p.with_extension("json.bak")).map_err(|_| e.clone())?;
            let mut b = Board::from_json(&t)?;
            b.id = id.to_string();
            Ok(b)
        }
    }
}

/// Saves a board (call off the UI thread).
pub fn save(b: &Board) -> Result<(), String> {
    let mut b = b.clone();
    b.prune_assets();
    let text = serde_json::to_string(&b).map_err(|e| e.to_string())?;
    write_atomic(&board_path(&b.id), text.as_bytes(), true).map_err(|e| e.to_string())?;
    with_index(|v| {
        match v.iter_mut().find(|e| e.id == b.id) {
            Some(e) => {
                e.name = b.name.clone();
                e.updated = b.updated;
            }
            None => v.push(Entry { id: b.id.clone(), name: b.name.clone(), created: b.created, updated: b.updated }),
        }
        save_index(v);
    });
    Ok(())
}

pub fn save_thumb(id: &str, jpeg: Option<&[u8]>) {
    let p = thumb_path(id);
    match jpeg {
        Some(d) => {
            let _ = write_atomic(&p, d, false);
        }
        None => {
            let _ = std::fs::remove_file(p);
        }
    }
}

pub fn rename(id: &str, name: &str) -> Result<(), String> {
    let mut b = load(id)?;
    b.name = name.to_string();
    b.updated = now_ms();
    save(&b)
}

/// A copy of a board under a new id ("name (copy)").
pub fn duplicate(id: &str, copy_word: &str) -> Result<String, String> {
    let mut b = load(id)?;
    b.id = crate::board::model::uid();
    b.name = format!("{} ({copy_word})", b.name);
    b.created = now_ms();
    b.updated = b.created;
    save(&b)?;
    let _ = std::fs::copy(thumb_path(id), thumb_path(&b.id));
    Ok(b.id)
}

/// Moves the board's file to the Recycle Bin (it can be brought back from there).
pub fn delete(id: &str) -> Result<(), String> {
    let p = board_path(id);
    recycle(&p)?;
    let _ = std::fs::remove_file(p.with_extension("json.bak"));
    let _ = std::fs::remove_file(thumb_path(id));
    with_index(|v| {
        v.retain(|e| e.id != id);
        save_index(v);
    });
    Ok(())
}

fn recycle(p: &Path) -> Result<(), String> {
    use windows::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW, SHFileOperationW};
    if !p.exists() {
        return Ok(());
    }
    // Two zeros at the end: the list of names ends there.
    let mut from: Vec<u16> = p.as_os_str().to_string_lossy().encode_utf16().collect();
    from.extend([0, 0]);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r == 0 { Ok(()) } else { Err(format!("recycle failed ({r})")) }
}

/// Boards made with DWS Whiteboard, copied in once (they stay where they were).
pub fn import_old_boards() -> usize {
    let Some(appdata) = std::env::var_os("APPDATA") else { return 0 };
    let old = PathBuf::from(appdata).join("DWS Whiteboard").join("boards");
    let Ok(rd) = std::fs::read_dir(&old) else { return 0 };
    let mut n = 0;
    for f in rd.flatten() {
        let p = f.path();
        if !p.extension().is_some_and(|e| e == "json") {
            continue;
        }
        let Ok(t) = std::fs::read_to_string(&p) else { continue };
        let Ok(mut b) = Board::from_json(&t) else { continue };
        if b.id.is_empty() || board_path(&b.id).exists() {
            b.id = crate::board::model::uid();
        }
        if save(&b).is_ok() {
            if let Some(j) = crate::board::render::thumbnail(&b) {
                save_thumb(&b.id, Some(&j));
            }
            n += 1;
        }
    }
    n
}

// ---------------------------------------------------------------- settings

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Opts {
    pub tool: String,
    pub pen_color: String,
    pub pen_size: f32,
    pub hl_color: String,
    pub hl_size: f32,
    pub ink_shape: bool,
    pub shape: String,
    pub shape_fill: String,
    pub shape_stroke: String,
    pub shape_sw: f32,
    pub line_color: String,
    pub line_sw: f32,
    pub line_start: bool,
    pub line_end: bool,
    pub line_dash: bool,
    pub sticky_color: String,
    pub text_color: String,
    pub text_size: f32,
    pub text_bold: bool,
    pub emoji: String,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            tool: "pen".into(),
            pen_color: "#1f1f1f".into(),
            pen_size: 4.0,
            hl_color: "#ffe066".into(),
            hl_size: 20.0,
            ink_shape: false,
            shape: "rect".into(),
            shape_fill: "transparent".into(),
            shape_stroke: "#1f1f1f".into(),
            shape_sw: 3.0,
            line_color: "#1f1f1f".into(),
            line_sw: 3.0,
            line_start: false,
            line_end: true,
            line_dash: false,
            sticky_color: "#fff3a0".into(),
            text_color: "#1f1f1f".into(),
            text_size: 24.0,
            text_bold: false,
            emoji: "👍".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "en" or "ar"; empty: the system's.
    pub lang: String,
    pub light: bool,
    pub dark_board: bool,
    #[serde(default = "yes")]
    pub auto_update: bool,
    pub last_update_check: i64,
    pub imported_old: bool,
    /// Window bounds in physical pixels.
    pub win: Option<(i32, i32, u32, u32)>,
    pub maximized: bool,
    pub opts: Opts,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { lang: String::new(), light: false, dark_board: false, auto_update: true, last_update_check: 0, imported_old: false, win: None, maximized: false, opts: Opts::default() }
    }
}

fn settings_path() -> PathBuf {
    dir().join("settings.json")
}

pub fn load_settings() -> Settings {
    std::fs::read_to_string(settings_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save_settings(s: &Settings) {
    if let Ok(t) = serde_json::to_string_pretty(s) {
        let _ = write_atomic(&settings_path(), t.as_bytes(), false);
    }
}
