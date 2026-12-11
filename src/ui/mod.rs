//! The window: the boards page, the open board and the dialogs.

mod canvas;
mod caption;
pub mod editor;
mod export;
pub mod images;

pub use canvas::bench;

slint::include_modules!();

use crate::board::model::*;
use crate::board::{chart, templates};
use crate::i18n::tr;
use crate::store::{self, Settings};
use editor::Editor;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    static SHOT: RefCell<Option<(String, String, String, bool)>> = const { RefCell::new(None) };
}

static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Runs `f` with the UI state; if it's busy (a callback re-entered), a moment later.
pub(crate) fn with(f: impl FnOnce(&mut Ui) + 'static) {
    let f = RefCell::new(Some(f));
    let done = UI.with(|cell| match cell.try_borrow_mut() {
        Ok(mut g) => {
            if let (Some(ui), Some(f)) = (g.as_mut(), f.borrow_mut().take()) {
                f(ui);
            }
            true
        }
        Err(_) => false,
    });
    if !done && let Some(f) = f.into_inner() {
        slint::Timer::single_shot(Duration::from_millis(1), move || with(f));
    }
}

/// Runs `f` once the current callback is over.
pub(crate) fn with_later(f: impl FnOnce(&mut Ui) + 'static) {
    slint::Timer::single_shot(Duration::ZERO, move || with(f));
}

/// Runs `job` on a worker thread, then `done` with its result on the UI thread.
pub(crate) fn spawn<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&mut Ui, T) + Send + 'static) {
    std::thread::spawn(move || {
        let r = job();
        let _ = slint::invoke_from_event_loop(move || with(move |u| done(u, r)));
    });
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

/// The chart being made or changed in the chart dialog.
struct ChartEdit {
    id: Option<String>,
    chart: Chart,
}

pub struct Ui {
    pub win: AppWindow,
    pub ed: Option<Editor>,
    ed_serial: u64,
    pub settings: Settings,
    grid_w: f32,
    search: String,
    thumbs: HashMap<String, (i64, Image)>,
    thumbs_loading: HashSet<String>,
    /// The board the rename or delete dialog is about ("" the open one).
    target: String,
    chart: Option<ChartEdit>,
    release: Option<crate::update::Release>,
    toast_seq: u64,
    saving: bool,
    thumb_due: bool,
    last_thumb: Instant,
    /// The shot mode: nothing is saved.
    no_save: bool,
    timers: Vec<slint::Timer>,
}

impl Ui {
    pub fn st(&self) -> State<'_> {
        self.win.global::<State>()
    }

    pub fn toast(&mut self, text: &str) {
        self.toast_seq += 1;
        let seq = self.toast_seq;
        self.st().set_toast(text.into());
        slint::Timer::single_shot(Duration::from_millis(2600), move || {
            with(move |u| {
                if u.toast_seq == seq {
                    u.st().set_toast("".into());
                }
            })
        });
    }

    // ------------------------------------------------------------ language and look

    fn apply_look(&mut self) {
        let ar = crate::i18n::is_arabic();
        let t = self.win.global::<Theme>();
        t.set_rtl(ar);
        t.set_light(self.settings.light);
        let win = self.win.clone_strong();
        let s = win.global::<State>();
        s.set_arabic(ar);
        s.set_light(self.settings.light);
        s.set_dark_board(self.settings.dark_board);
        s.set_auto_update(self.settings.auto_update);
        s.set_shortcuts(model(shortcuts()));
        if let Some(e) = self.ed.as_mut() {
            e.dark = !self.settings.light && self.settings.dark_board;
            e.rtl = ar;
            e.refresh(&self.win);
        }
        self.load_templates();
        self.refresh_home();
    }

    fn set_lang(&mut self, code: &str) {
        crate::i18n::set(code);
        self.settings.lang = code.to_string();
        self.save_settings();
        self.apply_look();
    }

    fn save_settings(&mut self) {
        if let Some(e) = &self.ed {
            self.settings.opts = e.opts.clone();
        }
        if !self.no_save {
            store::save_settings(&self.settings);
        }
    }

    // ------------------------------------------------------------ boards page

    fn load_templates(&mut self) {
        let ar = crate::i18n::is_arabic();
        let names: Vec<(String, String)> = templates::LIST.iter().map(|t| (t.key.to_string(), if ar { t.name_ar } else { t.name_en }.to_string())).collect();
        // Names now, pictures when drawn.
        let cards: Vec<TplCard> = names.iter().map(|(k, n)| TplCard { key: k.into(), name: n.into(), preview: Image::default() }).collect();
        self.st().set_templates(model(cards));
        spawn(
            move || {
                names
                    .iter()
                    .map(|(k, _)| {
                        let items = templates::instantiate(k, ar, 0.0, 0.0);
                        let pm = crate::board::render::render_items(&items, &HashMap::new(), "#ffffff", &crate::board::render::ExportOpts { scale: 1.0, pad: 30.0, fit: Some((440, 260)), transparent: false });
                        pm.map(|p| {
                            let mut b = SharedPixelBuffer::<slint::Rgba8Pixel>::new(p.width(), p.height());
                            b.make_mut_bytes().copy_from_slice(p.data());
                            b
                        })
                    })
                    .collect::<Vec<_>>()
            },
            |u, pics| {
                let m = u.st().get_templates();
                for (i, p) in pics.into_iter().enumerate() {
                    if let (Some(p), Some(mut c)) = (p, m.row_data(i)) {
                        c.preview = Image::from_rgba8_premultiplied(p);
                        m.set_row_data(i, c);
                    }
                }
            },
        );
    }

    pub fn refresh_home(&mut self) {
        let q = self.search.to_lowercase();
        let all = store::list();
        let list: Vec<&store::Entry> = all.iter().filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q)).collect();
        let cols = (((self.grid_w + 14.0) / 264.0).floor() as usize).max(1);
        let mut rows = vec![CardRow { kind: 0, cards: ModelRc::default() }];
        let mut want = Vec::new();
        for chunk in list.chunks(cols) {
            let cards: Vec<BoardCard> = chunk
                .iter()
                .map(|e| {
                    let thumb = match self.thumbs.get(&e.id) {
                        Some((at, img)) if *at == e.updated => Some(img.clone()),
                        _ => {
                            want.push((e.id.clone(), e.updated));
                            self.thumbs.get(&e.id).map(|t| t.1.clone())
                        }
                    };
                    BoardCard { id: e.id.as_str().into(), name: e.name.as_str().into(), when: when(e.updated).into(), has_thumb: thumb.is_some(), thumb: thumb.unwrap_or_default() }
                })
                .collect();
            rows.push(CardRow { kind: 1, cards: model(cards) });
        }
        rows.push(CardRow { kind: 2, cards: ModelRc::default() });
        let win = self.win.clone_strong();
        let s = win.global::<State>();
        s.set_board_count(all.len() as i32);
        // Keep the list (and its scroll place): change rows in place.
        let m = s.get_rows();
        match m.as_any().downcast_ref::<VecModel<CardRow>>() {
            Some(vm) => {
                while vm.row_count() > rows.len() {
                    vm.remove(vm.row_count() - 1);
                }
                for (i, r) in rows.into_iter().enumerate() {
                    if i < vm.row_count() {
                        vm.set_row_data(i, r);
                    } else {
                        vm.push(r);
                    }
                }
            }
            None => s.set_rows(model(rows)),
        }
        for (id, at) in want {
            if !self.thumbs_loading.insert(id.clone()) {
                continue;
            }
            spawn(
                move || {
                    let bytes = std::fs::read(store::thumb_path(&id)).ok();
                    let img = bytes.and_then(|b| image::load_from_memory(&b).ok()).map(|i| i.to_rgb8());
                    let buf = img.map(|i| SharedPixelBuffer::<slint::Rgb8Pixel>::clone_from_slice(i.as_raw(), i.width(), i.height()));
                    (id, at, buf)
                },
                |u, (id, at, buf)| {
                    u.thumbs_loading.remove(&id);
                    if let Some(b) = buf {
                        u.thumbs.insert(id, (at, Image::from_rgb8(b)));
                        if u.st().get_page() == 0 {
                            u.refresh_home();
                        }
                    } else {
                        // No picture yet: don't ask again for this version.
                        u.thumbs.insert(id, (at, Image::default()));
                    }
                },
            );
        }
    }

    fn new_board(&mut self, tpl: Option<&str>) {
        let mut b = Board::new(&tr("Untitled board"));
        b.bg = "grid".into();
        if let Some(k) = tpl {
            b.items = templates::instantiate(k, crate::i18n::is_arabic(), 0.0, 0.0);
            if let Some(t) = templates::LIST.iter().find(|t| t.key == k) {
                b.name = if crate::i18n::is_arabic() { t.name_ar } else { t.name_en }.to_string();
            }
        }
        if !self.no_save {
            let _ = store::save(&b);
        }
        self.show_board(b);
    }

    pub fn open_board(&mut self, id: &str) {
        let id = id.to_string();
        spawn(move || store::load(&id), |u, r| match r {
            Ok(b) => u.show_board(b),
            Err(e) => {
                crate::log::warn(&format!("open board: {e}"));
                u.toast(&tr("This board couldn't be opened."));
            }
        });
    }

    /// A board file from disk: copied in as a new board, then opened.
    pub fn open_file(&mut self, p: &Path) {
        let p = p.to_path_buf();
        spawn(
            move || {
                let t = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
                let mut b = Board::from_json(&t)?;
                b.id = uid();
                if b.name.trim().is_empty() {
                    b.name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                }
                b.updated = now_ms();
                store::save(&b)?;
                Ok::<Board, String>(b)
            },
            |u, r| match r {
                Ok(b) => u.show_board(b),
                Err(e) => {
                    crate::log::warn(&format!("open file: {e}"));
                    u.toast(&tr("That file isn't a board InkForge can read."));
                }
            },
        );
    }

    fn show_board(&mut self, b: Board) {
        self.close_board();
        self.ed_serial += 1;
        let serial = self.ed_serial;
        let done = move |d: canvas::Done| {
            let _ = slint::invoke_from_event_loop(move || {
                with(move |u| {
                    if u.ed_serial == serial
                        && let Some(e) = u.ed.as_mut()
                    {
                        e.picture(&u.win, d);
                    }
                })
            });
        };
        let dark = !self.settings.light && self.settings.dark_board;
        let mut e = Editor::new(b, self.settings.opts.clone(), dark, crate::i18n::is_arabic(), done);
        let win = self.win.clone_strong();
        let s = win.global::<State>();
        s.set_dialog(0);
        s.set_ink(ModelRc::default());
        s.set_lift_on(false);
        s.set_live_on(false);
        s.set_sel_on(false);
        s.set_bar_on(false);
        s.set_edit_on(false);
        s.set_fly("".into());
        s.set_base(Image::default());
        s.set_page(1);
        e.sync(&self.win);
        let tool = e.opts.tool.clone();
        e.set_tool(&self.win, &tool);
        self.ed = Some(e);
        self.push_opts();
        // The size comes from the canvas when it's laid out.
        let (w, h) = (self.win.window().size().width as f32, self.win.window().size().height as f32);
        let k = self.win.window().scale_factor();
        if let Some(e) = self.ed.as_mut() {
            e.dpr = k;
            if e.w < 2.0 {
                e.w = w / k;
                e.h = h / k;
            }
            e.refresh(&self.win);
        }
    }

    /// Saves and closes the open board.
    fn close_board(&mut self) {
        let Some(mut e) = self.ed.take() else { return };
        e.commit_edit(&self.win);
        self.settings.opts = e.opts.clone();
        if !self.no_save {
            if e.doc.dirty {
                e.doc.board.updated = now_ms();
            }
            e.doc.board.view = Some(e.view);
            let b = e.doc.board.clone();
            let thumb = e.save_due || self.thumb_due || !store::thumb_path(&b.id).exists();
            std::thread::spawn(move || {
                let _ = store::save(&b);
                if thumb {
                    store::save_thumb(&b.id, crate::board::render::thumbnail(&b).as_deref());
                }
                let _ = slint::invoke_from_event_loop(move || with(|u| u.refresh_home()));
            });
        }
        self.thumb_due = false;
        crate::board::render::forget_pictures();
    }

    fn go_home(&mut self) {
        self.close_board();
        let win = self.win.clone_strong();
        let s = win.global::<State>();
        s.set_page(0);
        s.set_base(Image::default());
        s.set_lift(Image::default());
        s.set_live(Image::default());
        s.set_ink(ModelRc::default());
        self.refresh_home();
    }

    /// The tool options as the window shows them.
    fn push_opts(&self) {
        let Some(e) = &self.ed else { return };
        let o = &e.opts;
        let win = self.win.clone_strong();
        let s = win.global::<State>();
        s.set_tool(o.tool.as_str().into());
        s.set_pen_color(o.pen_color.as_str().into());
        s.set_pen_size(o.pen_size);
        s.set_hl_color(o.hl_color.as_str().into());
        s.set_hl_size(o.hl_size);
        s.set_ink_shape(o.ink_shape);
        s.set_shape(o.shape.as_str().into());
        s.set_shape_fill(o.shape_fill.as_str().into());
        s.set_shape_stroke(o.shape_stroke.as_str().into());
        s.set_shape_sw(o.shape_sw);
        s.set_line_color(o.line_color.as_str().into());
        s.set_line_sw(o.line_sw);
        s.set_line_start(o.line_start);
        s.set_line_end(o.line_end);
        s.set_line_dash(o.line_dash);
        s.set_sticky_color(o.sticky_color.as_str().into());
        s.set_text_color(o.text_color.as_str().into());
        s.set_text_size(o.text_size);
        s.set_text_bold(o.text_bold);
        s.set_emoji(o.emoji.as_str().into());
    }

    // ------------------------------------------------------------ saving

    fn tick(&mut self) {
        if self.no_save {
            return;
        }
        let Some(e) = self.ed.as_mut() else { return };
        if (e.save_due || e.view_due) && !self.saving && !matches!(e.editing, Some(_)) {
            if e.doc.dirty {
                e.doc.board.updated = now_ms();
                e.doc.dirty = false;
                self.thumb_due = true;
            }
            e.doc.board.view = Some(e.view);
            e.save_due = false;
            e.view_due = false;
            let b = e.doc.board.clone();
            self.saving = true;
            self.st().set_save_state(1);
            spawn(move || store::save(&b), |u, r| {
                u.saving = false;
                u.st().set_save_state(if r.is_ok() { 0 } else { 2 });
                if let Err(err) = r {
                    crate::log::warn(&format!("save: {err}"));
                }
            });
        }
        if self.thumb_due && !self.saving && self.last_thumb.elapsed() > Duration::from_secs(4) {
            self.thumb_due = false;
            self.last_thumb = Instant::now();
            if let Some(e) = &self.ed {
                let b = e.doc.board.clone();
                std::thread::spawn(move || store::save_thumb(&b.id, crate::board::render::thumbnail(&b).as_deref()));
            }
        }
        if let Some(e) = &self.ed {
            self.st().set_stats(e.stats().into());
        }
    }

    fn save_now(&mut self) {
        if let Some(e) = self.ed.as_mut() {
            e.save_due = true;
        }
        self.saving = false;
        self.tick();
        self.toast(&tr("Saved"));
    }

    // ------------------------------------------------------------ actions

    fn act(&mut self, a: &str, v: &str) {
        let win = self.win.clone_strong();
        let s = win.global::<State>();
        match a {
            // Window and pages.
            "go-home" => self.go_home(),
            "new-board" => self.new_board(None),
            "template-board" => self.new_board(Some(v)),
            "open-board" => self.open_board(v),
            "open-file" => {
                let list = crate::files::open(&tr("Open board"), &[(tr("Boards"), "*.inkb;*.wboard;*.json")], false);
                if let Some(p) = list.into_iter().next() {
                    self.open_file(&p);
                }
            }
            "ask-rename" => {
                self.target = v.to_string();
                let name = if v.is_empty() { self.ed.as_ref().map(|e| e.doc.board.name.clone()).unwrap_or_default() } else { store::list().into_iter().find(|e| e.id == v).map(|e| e.name).unwrap_or_default() };
                s.set_rename_text(name.into());
                s.set_dialog(2);
            }
            "rename" => {
                let name = v.trim().to_string();
                s.set_dialog(0);
                if name.is_empty() {
                    return;
                }
                if self.target.is_empty() || self.ed.as_ref().is_some_and(|e| e.doc.board.id == self.target) {
                    if let Some(e) = self.ed.as_mut() {
                        e.doc.board.name = name;
                        e.doc.dirty = true;
                        e.save_due = true;
                        e.sync(&self.win);
                    }
                } else {
                    let id = self.target.clone();
                    spawn(move || store::rename(&id, &name), |u, _| u.refresh_home());
                }
            }
            "duplicate-board" => {
                let id = v.to_string();
                let word = tr("copy");
                spawn(move || store::duplicate(&id, &word), |u, _| u.refresh_home());
            }
            "save-board-file" => {
                let Ok(b) = store::load(v) else { return };
                if let Some(p) = crate::files::save(&tr("Save board"), &b.name, &[(tr("InkForge board"), "*.inkb")], "inkb") {
                    let json = b.to_file_json();
                    spawn(move || std::fs::write(p, json), |u, r| u.toast(&if r.is_ok() { tr("Saved") } else { tr("Saving failed") }));
                }
            }
            "ask-delete" => {
                self.target = v.to_string();
                let name = store::list().into_iter().find(|e| e.id == v).map(|e| e.name).unwrap_or_default();
                s.set_confirm_name(name.into());
                s.set_dialog(3);
            }
            "delete-board" => {
                s.set_dialog(0);
                let id = std::mem::take(&mut self.target);
                spawn(move || store::delete(&id), |u, r| {
                    if let Err(e) = r {
                        crate::log::warn(&format!("delete: {e}"));
                        u.toast(&tr("The board couldn't be deleted."));
                    }
                    u.refresh_home();
                });
            }

            // Settings.
            "lang" => self.set_lang(v),
            "light" => {
                self.settings.light = v == "1";
                self.save_settings();
                self.apply_look();
            }
            "dark-board" => {
                self.settings.dark_board = !self.settings.dark_board;
                self.save_settings();
                self.apply_look();
            }
            "auto-update" => {
                self.settings.auto_update = !self.settings.auto_update;
                s.set_auto_update(self.settings.auto_update);
                self.save_settings();
            }
            "open-data" => crate::files::reveal(&store::dir()),
            "check-update" => self.check_update(true),
            "install-update" => self.install_update(),

            // The board's look.
            "board-bg" | "board-bg-color" => {
                if let Some(e) = self.ed.as_mut() {
                    if a == "board-bg" {
                        e.doc.board.bg = v.into();
                    } else {
                        e.doc.board.bg_color = v.into();
                    }
                    e.doc.dirty = true;
                    e.save_due = true;
                    e.refresh(&self.win);
                }
            }

            // Tools.
            "tool" => {
                match v {
                    "image" => {
                        s.set_fly("".into());
                        images::pick();
                    }
                    "table" => s.set_dialog(5),
                    "chart" => self.open_chart_editor(None),
                    "templates" => s.set_dialog(4),
                    _ => {
                        let has_opts = matches!(v, "pen" | "highlighter" | "eraser" | "shape" | "line" | "sticky" | "text" | "stamp");
                        let fly = s.get_fly();
                        let same = self.ed.as_ref().is_some_and(|e| e.opts.tool == v);
                        if let Some(e) = self.ed.as_mut() {
                            e.set_tool(&self.win, v);
                        }
                        s.set_fly(if has_opts && (!same || fly != v) && (same || fly != "") { v.into() } else if has_opts && same && fly == "" { v.into() } else { "".into() });
                        if !has_opts {
                            s.set_fly("".into());
                        }
                    }
                }
                self.save_settings();
            }
            "pen-color" | "hl-color" | "pen-size" | "hl-size" | "ink-shape" | "shape" | "shape-fill" | "shape-stroke" | "shape-sw" | "line-color" | "line-sw" | "line-start" | "line-end" | "line-dash" | "sticky-color" | "text-color" | "text-size" | "text-bold" | "emoji" => {
                if let Some(e) = self.ed.as_mut() {
                    let o = &mut e.opts;
                    let n: f32 = v.parse().unwrap_or(0.0);
                    match a {
                        "pen-color" => o.pen_color = v.into(),
                        "hl-color" => o.hl_color = v.into(),
                        "pen-size" => o.pen_size = n,
                        "hl-size" => o.hl_size = n,
                        "ink-shape" => o.ink_shape = !o.ink_shape,
                        "shape" => o.shape = v.into(),
                        "shape-fill" => o.shape_fill = v.into(),
                        "shape-stroke" => o.shape_stroke = v.into(),
                        "shape-sw" => o.shape_sw = n,
                        "line-color" => o.line_color = v.into(),
                        "line-sw" => o.line_sw = n,
                        "line-start" => o.line_start = !o.line_start,
                        "line-end" => o.line_end = !o.line_end,
                        "line-dash" => o.line_dash = !o.line_dash,
                        "sticky-color" => o.sticky_color = v.into(),
                        "text-color" => o.text_color = v.into(),
                        "text-size" => o.text_size = n,
                        "text-bold" => o.text_bold = !o.text_bold,
                        _ => o.emoji = v.into(),
                    }
                    if a == "shape" {
                        e.set_tool(&self.win, "shape");
                    }
                    if a == "emoji" {
                        e.set_tool(&self.win, "stamp");
                    }
                }
                self.push_opts();
                self.save_settings();
            }
            "pick-color" => {
                let cur = match v {
                    "pen-color" => s.get_pen_color(),
                    "hl-color" => s.get_hl_color(),
                    "shape-fill" => s.get_shape_fill(),
                    "shape-stroke" => s.get_shape_stroke(),
                    "line-color" => s.get_line_color(),
                    "text-color" => s.get_text_color(),
                    "sel-color" => s.get_sel_color(),
                    "sel-fill" => s.get_sel_fill(),
                    _ => SharedString::new(),
                };
                let cur = if cur.starts_with('#') { cur } else { "#4f6bed".into() };
                s.set_pick_hex(cur);
                s.set_pick_for(v.into());
            }
            "pick-done" => {
                let hex = v.trim().to_string();
                let hex = if hex.starts_with('#') { hex } else { format!("#{hex}") };
                if crate::board::render::parse_color(&hex).is_none() {
                    self.toast(&tr("That isn't a color (try #4f6bed)."));
                    return;
                }
                let target = s.get_pick_for().to_string();
                s.set_pick_for("".into());
                self.act(&target, &hex);
            }

            // The selection.
            "sel-color" | "sel-fill" | "sel-size" | "sel-shape" | "sel-bold" | "sel-dash" | "sel-arrow-start" | "sel-arrow-end" | "sel-font" | "sel-center" => {
                if let Some(e) = self.ed.as_mut() {
                    e.sel_set(&self.win, a, v);
                }
            }
            "table" => {
                if let Some(e) = self.ed.as_mut() {
                    e.table_op(&self.win, v);
                }
            }
            "edit-text" => {
                if let Some(e) = self.ed.as_mut() {
                    let sel = e.doc.selected();
                    if sel.len() == 1 {
                        let it = sel[0].clone();
                        match &it.kind {
                            Kind::Table(_) => e.start_edit(&self.win, &it.id, Some((0, 0)), false),
                            _ if it.editable() => e.start_edit(&self.win, &it.id, None, false),
                            _ => {}
                        }
                    }
                }
            }
            "edit-chart" => {
                let id = self.ed.as_ref().and_then(|e| e.doc.selected().first().map(|i| i.id.clone()));
                self.open_chart_editor(id);
            }
            "duplicate" | "lock" | "delete" | "front" | "back" | "group" | "ungroup" | "select-all" | "undo" | "redo" | "copy" | "cut" | "clear-ink" => {
                s.set_bar_pop("".into());
                s.set_dialog(0);
                let Some(e) = self.ed.as_mut() else { return };
                match a {
                    "duplicate" => e.doc.duplicate(30.0),
                    "lock" => e.doc.toggle_lock(),
                    "delete" => {
                        e.doc.delete_selected();
                    }
                    "front" => e.doc.reorder(true),
                    "back" => e.doc.reorder(false),
                    "group" => e.doc.group(true),
                    "ungroup" => e.doc.group(false),
                    "select-all" => {
                        e.set_tool(&self.win, "select");
                        e.doc.select_all();
                    }
                    "undo" => e.undo(&self.win),
                    "redo" => e.redo(&self.win),
                    "copy" => e.copy(&self.win, false),
                    "cut" => e.copy(&self.win, true),
                    _ => {
                        e.doc.clear_ink();
                    }
                }
                e.save_due |= e.doc.dirty;
                e.refresh(&self.win);
            }
            "paste-here" => {
                s.set_ctx_on(false);
                if let Some(e) = self.ed.as_mut() {
                    let at = e.pointer_world;
                    e.paste(&self.win, at);
                }
            }
            "note-here" => {
                s.set_ctx_on(false);
                if let Some(e) = self.ed.as_mut() {
                    let (x, y) = e.pointer_world.unwrap_or_else(|| e.center());
                    e.new_sticky(&self.win, x, y);
                }
            }
            "copy-image" => {
                s.set_ctx_on(false);
                s.set_bar_pop("".into());
                if let Some(w) = self.export_what(true) {
                    spawn(move || export::copy_picture(&w), |u, r| u.toast(&if r.is_ok() { tr("Copied as a picture") } else { tr("Copying failed") }));
                }
            }
            "export-selection" => {
                s.set_ctx_on(false);
                s.set_bar_pop("".into());
                s.set_export_sel_only(true);
                s.set_dialog(7);
            }
            "export" => self.export(v),

            // View.
            "zoom-in" | "zoom-out" | "zoom-reset" | "zoom-fit" => {
                if let Some(e) = self.ed.as_mut() {
                    let (cx, cy) = (e.w / 2.0, e.h / 2.0);
                    match a {
                        "zoom-in" => e.zoom_at(&self.win, cx, cy, e.view.z * 1.2),
                        "zoom-out" => e.zoom_at(&self.win, cx, cy, e.view.z / 1.2),
                        "zoom-reset" => e.zoom_at(&self.win, cx, cy, 1.0),
                        _ => e.fit(&self.win),
                    }
                }
            }

            // Inserting.
            "insert-template" => {
                s.set_dialog(0);
                if let Some(e) = self.ed.as_mut() {
                    let items = templates::instantiate(v, e.rtl, 0.0, 0.0);
                    e.add_centered(&self.win, items, None);
                    if let Some(bb) = e.bbox_of_selection() {
                        e.show_rect(&self.win, bb);
                    }
                }
            }
            "insert-table" => {
                s.set_dialog(0);
                let (rows, cols, header) = (s.get_table_rows().clamp(1, 60) as usize, s.get_table_cols().clamp(1, 30) as usize, s.get_table_header());
                if let Some(e) = self.ed.as_mut() {
                    let (cw, rh) = (150.0, 44.0);
                    let t = Table {
                        x: 0.0,
                        y: 0.0,
                        w: cw * cols as f32,
                        h: rh * rows as f32,
                        rows,
                        cols,
                        cells: vec![vec![String::new(); cols]; rows],
                        header,
                        header_color: "#4f6bed".into(),
                        font_size: 15.0,
                        rtl: e.rtl.then_some(true),
                    };
                    e.add_centered(&self.win, vec![Item::new(Kind::Table(t))], None);
                }
            }
            "chart-preset" | "chart-kind" | "chart-title" | "chart-add-row" | "chart-del-row" | "chart-add-series" | "chart-del-series" => self.chart_change(a, v),
            "chart-done" => self.chart_done(),
            _ => crate::log::warn(&format!("unknown action {a} {v}")),
        }
    }

    // ------------------------------------------------------------ charts

    pub fn open_chart_editor(&mut self, id: Option<String>) {
        let ar = crate::i18n::is_arabic();
        let existing = id.as_ref().and_then(|id| self.ed.as_ref()?.doc.get(id)).and_then(|i| match &i.kind {
            Kind::Chart(c) => Some(c.clone()),
            _ => None,
        });
        let chart = existing.clone().unwrap_or_else(|| {
            let p = chart::presets(ar).into_iter().next().unwrap();
            Chart { x: 0.0, y: 0.0, w: 520.0, h: 340.0, chart_type: p.chart_type.into(), title: p.title, labels: p.labels, series: p.series, colors: None }
        });
        let win = self.win.clone_strong();
        let s = win.global::<State>();
        s.set_chart_presets(model(chart::presets(ar).into_iter().map(|p| ChartPreset { key: p.key.into(), name: p.name.into(), kind: p.chart_type.into() }).collect()));
        s.set_chart_editing(existing.is_some());
        self.chart = Some(ChartEdit { id: existing.is_some().then_some(id).flatten(), chart });
        self.push_chart(true);
        s.set_dialog(6);
    }

    /// The chart dialog's fields and preview; `grid` also rebuilds the grid
    /// (not while typing in it, or the cursor would jump).
    fn push_chart(&self, grid: bool) {
        let Some(ce) = &self.chart else { return };
        let c = &ce.chart;
        let win = self.win.clone_strong();
        let s = win.global::<State>();
        if grid {
            s.set_chart_kind(c.chart_type.as_str().into());
            s.set_chart_title(c.title.as_str().into());
            s.set_chart_series(model(c.series.iter().map(|x| SharedString::from(x.name.as_str())).collect()));
            let rows: Vec<ChartRow> = c
                .labels
                .iter()
                .enumerate()
                .map(|(i, l)| ChartRow { label: l.as_str().into(), values: model(c.series.iter().map(|x| SharedString::from(x.values.get(i).map(|v| chart::fmt_num(*v)).unwrap_or_default())).collect()) })
                .collect();
            s.set_chart_rows(model(rows));
        }
        let item = Item::new(Kind::Chart(c.clone()));
        let pm = crate::board::render::render_items(std::slice::from_ref(&item), &HashMap::new(), "#ffffff", &crate::board::render::ExportOpts { scale: 1.0, pad: 0.0, fit: Some((520, 340)), transparent: true });
        if let Some(p) = pm {
            let mut b = SharedPixelBuffer::<slint::Rgba8Pixel>::new(p.width(), p.height());
            b.make_mut_bytes().copy_from_slice(p.data());
            s.set_chart_preview(Image::from_rgba8_premultiplied(b));
        }
    }

    fn chart_change(&mut self, a: &str, v: &str) {
        let ar = crate::i18n::is_arabic();
        let Some(ce) = self.chart.as_mut() else { return };
        let c = &mut ce.chart;
        let mut grid = true;
        match a {
            "chart-preset" => {
                if let Some(p) = chart::presets(ar).into_iter().find(|p| p.key == v) {
                    c.chart_type = p.chart_type.into();
                    c.title = p.title;
                    c.labels = p.labels;
                    c.series = p.series;
                }
            }
            "chart-kind" => c.chart_type = v.into(),
            "chart-title" => {
                c.title = v.into();
                grid = false;
            }
            "chart-add-row" if c.labels.len() < 24 => {
                c.labels.push(format!("{} {}", tr("Item"), c.labels.len() + 1));
                for s in &mut c.series {
                    s.values.push(0.0);
                }
            }
            "chart-del-row" if c.labels.len() > 1 => {
                c.labels.pop();
                for s in &mut c.series {
                    s.values.truncate(c.labels.len());
                }
            }
            "chart-add-series" if c.series.len() < 6 => {
                let n = c.labels.len();
                c.series.push(Series { name: format!("{} {}", tr("Series"), c.series.len() + 1), values: vec![0.0; n], color: None });
            }
            "chart-del-series" if c.series.len() > 1 => {
                c.series.pop();
            }
            _ => {}
        }
        self.push_chart(grid);
    }

    fn chart_cell(&mut self, row: i32, col: i32, text: &str) {
        let Some(ce) = self.chart.as_mut() else { return };
        let c = &mut ce.chart;
        let r = row.max(0) as usize;
        if col < 0 {
            if let Some(l) = c.labels.get_mut(r) {
                *l = text.to_string();
            }
        } else if let Some(s) = c.series.get_mut(col as usize) {
            let v: f64 = text.trim().replace(',', "").replace('٫', ".").parse().unwrap_or(0.0);
            if s.values.len() <= r {
                s.values.resize(r + 1, 0.0);
            }
            s.values[r] = v;
        }
        self.push_chart(false);
    }

    fn chart_done(&mut self) {
        self.st().set_dialog(0);
        let Some(ce) = self.chart.take() else { return };
        let Some(e) = self.ed.as_mut() else { return };
        match ce.id {
            Some(id) => {
                e.doc.checkpoint();
                if let Some(it) = e.doc.get_mut(&id)
                    && let Kind::Chart(c) = &mut it.kind
                {
                    let (x, y, w, h) = (c.x, c.y, c.w, c.h);
                    *c = ce.chart;
                    (c.x, c.y, c.w, c.h) = (x, y, w, h);
                }
                e.doc.changed();
                e.save_due = true;
                e.refresh(&self.win);
            }
            None => e.add_centered(&self.win, vec![Item::new(Kind::Chart(ce.chart))], None),
        }
    }

    // ------------------------------------------------------------ export

    fn export_what(&self, only_sel: bool) -> Option<export::What> {
        let e = self.ed.as_ref()?;
        let items: Vec<Item> = if only_sel && !e.doc.sel.is_empty() { e.doc.selected().into_iter().cloned().collect() } else { e.doc.board.items.clone() };
        if items.is_empty() {
            return None;
        }
        Some(export::What { items, assets: e.doc.board.assets.clone(), bg_color: e.doc.board.bg_color.clone(), name: e.doc.board.name.clone() })
    }

    fn export(&mut self, kind: &str) {
        let win = self.win.clone_strong();
        let s = win.global::<State>();
        let only = s.get_export_sel_only() && s.get_has_sel();
        s.set_dialog(0);
        let Some(w) = self.export_what(only) else {
            self.toast(&tr("The board is empty."));
            return;
        };
        if kind == "clip" {
            spawn(move || export::copy_picture(&w), |u, r| u.toast(&if r.is_ok() { tr("Copied as a picture") } else { tr("Copying failed") }));
            return;
        }
        let (label, pat, ext) = match kind {
            "png" => (tr("PNG picture"), "*.png", "png"),
            "jpg" => (tr("JPEG picture"), "*.jpg", "jpg"),
            "pdf" => (tr("PDF document"), "*.pdf", "pdf"),
            _ => (tr("InkForge board"), "*.inkb", "inkb"),
        };
        let Some(path) = crate::files::save(&tr("Export"), &w.name, &[(label, pat)], ext) else { return };
        let board = self.ed.as_ref().map(|e| e.doc.board.clone());
        let kind = kind.to_string();
        spawn(
            move || {
                let data = match kind.as_str() {
                    "png" => export::png(&w)?,
                    "jpg" => export::jpeg(&w)?,
                    "pdf" => export::pdf(&w)?,
                    _ => export::board_file(board.as_ref().ok_or("no board")?, &w, only).into_bytes(),
                };
                std::fs::write(&path, data).map_err(|e| e.to_string())?;
                Ok::<PathBuf, String>(path)
            },
            |u, r| match r {
                Ok(_) => u.toast(&tr("Exported")),
                Err(e) => {
                    crate::log::warn(&format!("export: {e}"));
                    u.toast(&tr("Export failed"));
                }
            },
        );
    }

    // ------------------------------------------------------------ updates

    fn check_update(&mut self, by_hand: bool) {
        let win = self.win.clone_strong();
        let s = win.global::<State>();
        if by_hand {
            s.set_upd_state(1);
        }
        spawn(crate::update::check, move |u, r| {
            let win = u.win.clone_strong();
        let s = win.global::<State>();
            u.settings.last_update_check = now_ms();
            u.save_settings();
            match r {
                Ok(Some(rel)) => {
                    s.set_upd_state(3);
                    s.set_upd_version(rel.version.as_str().into());
                    s.set_upd_notes(rel.notes.as_str().into());
                    u.release = Some(rel);
                    if !by_hand {
                        s.set_dialog(9);
                    }
                }
                Ok(None) => s.set_upd_state(if by_hand { 2 } else { 0 }),
                Err(e) => {
                    crate::log::warn(&format!("update check: {e}"));
                    s.set_upd_state(if by_hand { 4 } else { 0 });
                }
            }
        });
    }

    fn install_update(&mut self) {
        let Some(rel) = self.release.clone() else { return };
        self.st().set_upd_state(5);
        // Save first: the update closes this copy.
        if let Some(e) = self.ed.as_mut() {
            e.save_due = true;
        }
        self.tick();
        std::thread::spawn(move || {
            let r = crate::update::install(&rel, &mut |got, total| {
                let p = if total > 0 { got as f32 / total as f32 } else { 0.0 };
                let _ = slint::invoke_from_event_loop(move || with(move |u| u.st().set_upd_progress(p)));
            });
            let _ = slint::invoke_from_event_loop(move || {
                with(move |u| match r {
                    Ok(()) => u.quit(),
                    Err(e) => {
                        u.st().set_upd_state(4);
                        u.toast(&e);
                    }
                })
            });
        });
    }

    // ------------------------------------------------------------ window

    fn key(&mut self, text: &str, mods: i32) -> bool {
        let ctrl = mods & 1 != 0;
        let k = text.to_lowercase();
        if ctrl && k == "s" {
            self.save_now();
            return true;
        }
        if ctrl && k == "e" && self.ed.is_some() {
            self.st().set_export_sel_only(false);
            self.st().set_dialog(7);
            return true;
        }
        if text == "?" && self.ed.as_ref().is_some_and(|e| e.editing.is_none()) {
            self.st().set_dialog(8);
            return true;
        }
        let Some(e) = self.ed.as_mut() else { return false };
        let r = e.key(&self.win, text, mods);
        let tool = e.opts.tool.clone();
        if self.st().get_tool() != tool.as_str() {
            self.st().set_tool(tool.into());
        }
        r
    }

    fn toggle_maximized(&mut self) {
        let m = !self.win.window().is_maximized();
        self.win.window().set_maximized(m);
        self.st().set_maximized(m);
    }

    pub fn quit(&mut self) {
        self.close_board_now();
        let w = self.win.window();
        self.settings.maximized = w.is_maximized();
        if !w.is_maximized() && !w.is_minimized() {
            let (p, s) = (w.position(), w.size());
            self.settings.win = Some((p.x, p.y, s.width, s.height));
        }
        self.save_settings();
        let _ = self.win.hide();
        let _ = slint::quit_event_loop();
    }

    /// Saves the open board before quitting (here, not on a worker).
    fn close_board_now(&mut self) {
        let Some(mut e) = self.ed.take() else { return };
        e.commit_edit(&self.win);
        self.settings.opts = e.opts.clone();
        if self.no_save {
            return;
        }
        if e.doc.dirty {
            e.doc.board.updated = now_ms();
        }
        e.doc.board.view = Some(e.view);
        let _ = store::save(&e.doc.board);
        if e.save_due || self.thumb_due || !store::thumb_path(&e.doc.board.id).exists() {
            store::save_thumb(&e.doc.board.id, crate::board::render::thumbnail(&e.doc.board).as_deref());
        }
    }

    fn grab_hwnd(&mut self) {
        let hwnd = hwnd_of(&self.win);
        if hwnd == 0 || hwnd == MAIN_HWND.swap(hwnd, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        decorate(hwnd);
        caption::install(hwnd);
        crate::pen::install(hwnd);
        crate::files::set_owner(hwnd);
        unsafe {
            windows::Win32::UI::Shell::DragAcceptFiles(windows::Win32::Foundation::HWND(hwnd as _), true);
        }
    }
}

/// The time a board changed, the way people say it.
fn when(ms: i64) -> String {
    let ago = (now_ms() - ms).max(0) / 1000;
    if ago < 60 {
        return tr("Just now");
    }
    if ago < 3600 {
        return crate::trf!("{} min ago", ago / 60);
    }
    if ago < 86400 {
        return crate::trf!("{} h ago", ago / 3600);
    }
    let days = ago / 86400;
    if days == 1 {
        return tr("Yesterday");
    }
    if days < 7 {
        return crate::trf!("{} days ago", days);
    }
    // The date (y-m-d from days since 1970).
    let z = ms / 86_400_000 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{d}/{m}/{y}")
}

fn shortcuts() -> Vec<ShortcutRow> {
    let rows: [(&str, &str); 22] = [
        ("V", crate::i18n::mark("Select")),
        ("H / Space", crate::i18n::mark("Pan")),
        ("P", crate::i18n::mark("Pen")),
        ("I", crate::i18n::mark("Highlighter")),
        ("E", crate::i18n::mark("Eraser")),
        ("L", crate::i18n::mark("Lasso select")),
        ("R", crate::i18n::mark("Shapes")),
        ("A", crate::i18n::mark("Line / arrow")),
        ("N", crate::i18n::mark("Sticky note")),
        ("T", crate::i18n::mark("Text")),
        ("K", crate::i18n::mark("Laser pointer")),
        ("Ctrl+Z / Ctrl+Y", crate::i18n::mark("Undo / redo")),
        ("Ctrl+C / X / V", crate::i18n::mark("Copy / cut / paste")),
        ("Ctrl+D", crate::i18n::mark("Duplicate")),
        ("Ctrl+G", crate::i18n::mark("Group / ungroup")),
        ("Ctrl+A", crate::i18n::mark("Select all")),
        ("Del", crate::i18n::mark("Delete")),
        ("[ / ]", crate::i18n::mark("Send to back / bring to front")),
        ("Shift", crate::i18n::mark("Straight lines, even shapes")),
        ("Alt + drag", crate::i18n::mark("Drag a copy")),
        ("Ctrl + wheel", crate::i18n::mark("Zoom")),
        ("Ctrl+0 / Ctrl+1", crate::i18n::mark("Fit / 100%")),
    ];
    rows.iter().map(|(k, w)| ShortcutRow { keys: (*k).into(), what: tr(w).into() }).collect()
}

fn hwnd_of(win: &AppWindow) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = win.window().window_handle();
    match handle.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Rounded corners and the app icon.
fn decorate(hwnd: isize) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTSIZE, LoadImageW, SendMessageW, WM_SETICON};
    let h = HWND(hwnd as _);
    unsafe {
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as _, size_of::<i32>() as u32);
        let round: i32 = 2;
        let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const i32 as _, size_of::<i32>() as u32);
        if let Ok(module) = GetModuleHandleW(None)
            && let Ok(icon) = LoadImageW(Some(module.into()), windows::core::PCWSTR(1 as _), IMAGE_ICON, 0, 0, LR_DEFAULTSIZE)
        {
            SendMessageW(h, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(icon.0 as isize)));
            SendMessageW(h, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(icon.0 as isize)));
        }
    }
}

/// Files dropped on the window (WM_DROPFILES, from pen.rs's subclass).
pub fn files_dropped(paths: Vec<PathBuf>, x: f32, y: f32) {
    with(move |u| {
        let at = u.ed.as_ref().map(|e| {
            // Window pixels to board: the canvas starts under the title bar.
            let k = u.win.window().scale_factor();
            e.view.to_world(x / k, y / k - 40.0)
        });
        images::dropped(paths, at);
    });
}

fn wire(win: &AppWindow) {
    let api = win.global::<Api>();
    api.on_minimize({
        let w = win.as_weak();
        move || {
            if let Some(w) = w.upgrade() {
                w.window().set_minimized(true);
            }
        }
    });
    api.on_maximize(|| with(|u| u.toggle_maximized()));
    api.on_close(|| with(|u| u.quit()));
    api.on_drag_window(|| {});
    api.on_act(|a, v| {
        let (a, v) = (a.to_string(), v.to_string());
        with(move |u| u.act(&a, &v));
    });
    api.on_parse_color(|s| editor::to_slint(s.trim()));
    api.on_pointer(|k, b, x, y, m| {
        with(move |u| {
            if let Some(e) = u.ed.as_mut() {
                e.pointer(&u.win, k, b, x, y, m);
            }
        })
    });
    api.on_wheel(|dx, dy, x, y, m| {
        with(move |u| {
            if let Some(e) = u.ed.as_mut() {
                e.wheel(&u.win, -dx, -dy, x, y, m);
            }
        })
    });
    api.on_canvas_size(|w, h| {
        with(move |u| {
            let k = u.win.window().scale_factor();
            if let Some(e) = u.ed.as_mut() {
                e.resized(&u.win, w, h, k);
            }
        })
    });
    api.on_key(|t, m| UI.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|u| u.key(&t, m)))).unwrap_or(false));
    api.on_edit_changed(|t| {
        let t = t.to_string();
        with(move |u| {
            if let Some(e) = u.ed.as_mut() {
                e.edit_changed(&u.win, &t);
            }
        })
    });
    api.on_edit_done(|d| {
        with(move |u| {
            if let Some(e) = u.ed.as_mut() {
                if d == 0 {
                    e.commit_edit(&u.win);
                } else {
                    e.edit_next_cell(&u.win, d);
                }
            }
        })
    });
    api.on_grid_width(|w| {
        with(move |u| {
            if (u.grid_w - w).abs() > 0.5 {
                let before = (((u.grid_w + 14.0) / 264.0).floor() as usize).max(1);
                u.grid_w = w;
                let after = (((w + 14.0) / 264.0).floor() as usize).max(1);
                if before != after || u.st().get_rows().row_count() == 0 {
                    u.refresh_home();
                }
            }
        })
    });
    api.on_search_changed(|t| {
        let t = t.to_string();
        with(move |u| {
            u.search = t;
            u.refresh_home();
        })
    });
    api.on_chart_cell(|r, c, t| {
        let t = t.to_string();
        with(move |u| u.chart_cell(r, c, &t));
    });
    api.on_chart_series_name(|i, t| {
        let t = t.to_string();
        with(move |u| {
            if let Some(ce) = u.chart.as_mut()
                && let Some(s) = ce.chart.series.get_mut(i.max(0) as usize)
            {
                s.name = t;
            }
            u.push_chart(false);
        })
    });
}

/// Development: shows `page` off screen, saves a picture of it and quits.
/// Pages: home, board (arg: a template), and the dialogs (settings,
/// templates, table, chart, export, shortcuts, color, rename, delete, update).
pub fn shot(page: &str, arg: &str, out: &str, arabic: bool) {
    SHOT.with(|s| *s.borrow_mut() = Some((page.to_string(), arg.to_string(), out.to_string(), arabic)));
    run(None);
}

fn take_shot() {
    let Some((page, arg, out, arabic)) = SHOT.with(|s| s.borrow().clone()) else { return };
    let page2 = page.clone();
    with(move |u| {
        u.no_save = !matches!(page.as_str(), "home");
        u.set_lang(if arabic { "ar" } else { "en" });
        let (w, h) = std::env::var("INKFORGE_SIZE").ok().and_then(|v| v.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))).unwrap_or((1240.0, 800.0));
        u.win.window().set_size(slint::LogicalSize::new(w, h));
        u.win.window().set_position(slint::LogicalPosition::new(-4000.0, -4000.0));
        let _ = u.win.show();
        if page != "home" {
            let mut b = Board::new(&if arabic { "لوحة تجريبية".to_string() } else { "Demo board".to_string() });
            b.bg = "dots".into();
            let k = if arg.is_empty() { "brainstorm" } else { arg.as_str() };
            b.items = templates::instantiate(k, arabic, 0.0, 0.0);
            u.show_board(b);
            if let Some(e) = u.ed.as_mut() {
                e.set_tool(&u.win, "select");
            }
        }
        let win = u.win.clone_strong();
        let s = win.global::<State>();
        match page.as_str() {
            "settings" => s.set_dialog(1),
            "rename" => u.act("ask-rename", ""),
            "templates" => s.set_dialog(4),
            "table" => s.set_dialog(5),
            "chart" => u.open_chart_editor(None),
            "export" => s.set_dialog(7),
            "shortcuts" => s.set_dialog(8),
            "update" => {
                s.set_upd_state(3);
                s.set_upd_version("0.2.0".into());
                s.set_upd_notes("• Faster drawing\n• New templates".into());
                s.set_dialog(9);
            }
            "clear" => s.set_dialog(10),
            "color" => u.act("pick-color", "pen-color"),
            // Draws with the pointer as a person would: a pen stroke, a
            // rectangle, a sticky moved, text typed (checks the editor's paths).
            "draw" => {
                with_later(|u| {
                    let Some(e) = u.ed.as_mut() else { return };
                    let w = u.win.clone_strong();
                    e.set_tool(&w, "pen");
                    e.pointer(&w, 0, 1, 300.0, 600.0, 0);
                    for i in 0..60 {
                        let a = i as f32 / 59.0 * std::f32::consts::TAU;
                        e.pointer(&w, 2, 1, 360.0 + 60.0 * a.cos(), 600.0 + 40.0 * a.sin(), 0);
                    }
                    e.pointer(&w, 1, 1, 420.0, 600.0, 0);
                    e.set_tool(&w, "shape");
                    e.pointer(&w, 0, 1, 520.0, 560.0, 0);
                    e.pointer(&w, 2, 1, 600.0, 620.0, 0);
                    e.pointer(&w, 2, 1, 680.0, 680.0, 0);
                    e.pointer(&w, 1, 1, 680.0, 680.0, 0);
                    // Move the first sticky by 120 px.
                    e.set_tool(&w, "select");
                    let st = e.doc.board.items.iter().find(|i| matches!(i.kind, Kind::Sticky(_))).map(crate::board::geom::bbox);
                    if let Some(bb) = st {
                        let (x, y) = e.view.to_screen(bb.cx(), bb.cy());
                        e.pointer(&w, 0, 1, x, y, 0);
                        e.pointer(&w, 2, 1, x + 60.0, y + 10.0, 0);
                        e.pointer(&w, 2, 1, x + 120.0, y + 20.0, 0);
                        e.pointer(&w, 1, 1, x + 120.0, y + 20.0, 0);
                    }
                    // Text.
                    e.set_tool(&w, "text");
                    e.pointer(&w, 0, 1, 800.0, 620.0, 0);
                    e.pointer(&w, 1, 1, 800.0, 620.0, 0);
                    w.global::<State>().set_edit_text("Hello InkForge مرحبا".into());
                    e.edit_changed(&w, "Hello InkForge مرحبا");
                    e.commit_edit(&w);
                    println!("items after drawing: {}, undo: {}", e.doc.board.items.len(), e.doc.can_undo());
                });
            }
            // A stroke still being drawn, or lifted: the two pictures must match.
            "ink" | "inkup" | "resize" | "resizeup" | "typeresize" => {
                let typing = page == "typeresize";
                let up = page.ends_with("up") || typing;
                let text_only = page.contains("resize");
                with_later(move |u| {
                    let Some(e) = u.ed.as_mut() else { return };
                    let w = u.win.clone_strong();
                    if !text_only {
                    e.set_tool(&w, "pen");
                    e.opts.pen_size = 16.0;
                    e.pointer(&w, 0, 1, 90.0, 150.0, 0);
                    for i in 0..80 {
                        let t = i as f32 / 79.0;
                        e.pointer(&w, 2, 1, 90.0 + 1000.0 * t, 150.0 + 120.0 * (t * 9.0).sin(), 0);
                    }
                    if up {
                        e.pointer(&w, 1, 1, 1090.0, 150.0 + 120.0 * 9f32.sin(), 0);
                    }
                    return;
                    }
                    // A text box widened from its right handle.
                    e.set_tool(&w, "text");
                    e.pointer(&w, 0, 1, 300.0, 500.0, 0);
                    e.pointer(&w, 1, 1, 300.0, 500.0, 0);
                    w.global::<State>().set_edit_text("Ali".into());
                    e.edit_changed(&w, "Ali");
                    if !typing {
                        e.commit_edit(&w);
                        e.set_tool(&w, "select");
                    }
                    let bb = e.doc.selected().first().map(|i| crate::board::geom::bbox(i));
                    if let Some(bb) = bb {
                        let (x, y) = e.view.to_screen(bb.right(), bb.cy());
                        e.pointer(&w, 0, 1, x, y, 0);
                        e.pointer(&w, 2, 1, x + 150.0, y, 0);
                        e.pointer(&w, 2, 1, x + 300.0, y, 0);
                        if up {
                            e.pointer(&w, 1, 1, x + 300.0, y, 0);
                        }
                    }
                });
            }
            // Lines fastened to boxes and to each other.
            "ports" | "links" | "linkslive" | "group" => {
                let page3 = page.clone();
                with_later(move |u| {
                    let Some(e) = u.ed.as_mut() else { return };
                    let w = u.win.clone_strong();
                    use crate::board::links::port;
                    let grab = |e: &mut crate::ui::editor::Editor, id: &str, side: &str| {
                        let it = e.doc.get(id).unwrap().clone();
                        let (x, y) = port(&it, side).unwrap();
                        let (sx, sy) = e.view.to_screen(x, y);
                        let (ox, oy) = crate::board::links::outward(side);
                        (sx + ox * 20.0, sy + oy * 20.0)
                    };
                    let shape_at = |e: &mut crate::ui::editor::Editor, x: f32, y: f32| -> String {
                        e.set_tool(&w, "shape");
                        e.pointer(&w, 0, 1, x, y, 0);
                        e.pointer(&w, 1, 1, x, y, 0);
                        e.doc.board.items.last().unwrap().id.clone()
                    };
                    let a = shape_at(e, 250.0, 300.0);
                    e.set_tool(&w, "select");
                    // Hover the box: its pull handles show.
                    e.pointer(&w, 2, 0, 250.0, 300.0, 0);
                    if page3 == "ports" {
                        return;
                    }
                    let (gx, gy) = grab(e, &a, "e");
                    e.pointer(&w, 2, 0, gx, gy, 0);
                    e.pointer(&w, 0, 1, gx, gy, 0);
                    e.pointer(&w, 2, 1, 500.0, 330.0, 0);
                    e.pointer(&w, 2, 1, 650.0, 360.0, 0);
                    e.pointer(&w, 1, 1, 650.0, 360.0, 0);
                    let l1 = e.doc.board.items.last().unwrap().id.clone();
                    let b = shape_at(e, 950.0, 520.0);
                    e.set_tool(&w, "select");
                    e.pointer(&w, 2, 0, 950.0, 520.0, 0);
                    let (gx, gy) = grab(e, &b, "w");
                    e.pointer(&w, 2, 0, gx, gy, 0);
                    e.pointer(&w, 0, 1, gx, gy, 0);
                    e.pointer(&w, 2, 1, 760.0, 420.0, 0);
                    // Near the first line's free end: it fastens there.
                    e.pointer(&w, 2, 1, 655.0, 364.0, 0);
                    e.pointer(&w, 1, 1, 655.0, 364.0, 0);
                    if page3 == "group" {
                        e.doc.set_selection([a.clone(), b.clone()]);
                        e.doc.group(true);
                        e.doc.set_selection([a.clone()]);
                        println!("group: picking one box selects {}", e.doc.sel.len());
                    }
                    // Move the first box down.
                    let it = e.doc.get(&a).unwrap().clone();
                    let bb = crate::board::geom::bbox(&it);
                    let (x, y) = e.view.to_screen(bb.cx(), bb.cy());
                    e.pointer(&w, 2, 0, x, y, 0);
                    e.pointer(&w, 0, 1, x, y, 0);
                    e.pointer(&w, 2, 1, x + 20.0, y + 80.0, 0);
                    e.pointer(&w, 2, 1, x + 40.0, y + 170.0, 0);
                    if page3 != "linkslive" {
                        e.pointer(&w, 1, 1, x + 40.0, y + 170.0, 0);
                    } else {
                        let st = w.global::<State>();
                        println!("lift on {} at {:?},{:?}  live on {}  sel y {:?}", st.get_lift_on(), st.get_lift_x(), st.get_lift_y(), st.get_live_on(), st.get_sel_y());
                    }
                    for it in &e.doc.board.items {
                        if let Kind::Line(l) = &it.kind {
                            println!("line {} from {:?} to {:?} ({:.0},{:.0})-({:.0},{:.0})", &it.id[..4], l.from.as_ref().map(|k| (&k.id[..4], &k.side)), l.to.as_ref().map(|k| (&k.id[..4], &k.side)), l.x1, l.y1, l.x2, l.y2);
                        } else {
                            println!("item {}", &it.id[..4]);
                        }
                    }
                    let _ = (l1, b);
                });
            }
            // Pans in small steps (each picture reuses the last one's pixels).
            "pan" => {
                for i in 1..=12 {
                    slint::Timer::single_shot(Duration::from_millis(300 + i * 70), move || {
                        with(move |u| {
                            if let Some(e) = u.ed.as_mut() {
                                let w = u.win.clone_strong();
                                e.wheel(&w, 13.0, 7.0, 0.0, 0.0, 0);
                            }
                        })
                    });
                }
            }
            "flyout" => {
                if let Some(e) = u.ed.as_mut() {
                    e.set_tool(&u.win, "pen");
                }
                s.set_fly("pen".into());
            }
            "menu" | "select" => {
                if page == "menu" {
                    s.set_ctx_x(300.0);
                    s.set_ctx_y(200.0);
                    s.set_ctx_sel(true);
                    s.set_ctx_on(true);
                }
                if let Some(e) = u.ed.as_mut() {
                    let id = e.doc.board.items.iter().find(|i| matches!(i.kind, Kind::Sticky(_))).map(|i| i.id.clone());
                    if let Some(id) = id {
                        e.doc.set_selection([id]);
                    }
                    e.refresh(&u.win);
                }
            }
            _ => {}
        }
    });
    let out2 = out.clone();
    slint::Timer::single_shot(Duration::from_millis(1800), move || {
        with(move |u| {
            if page2 == "select" {
                if let Some(e) = u.ed.as_mut() {
                    e.fit(&u.win);
                }
            }
            let _ = u;
        })
    });
    slint::Timer::single_shot(Duration::from_millis(3200), move || {
        with(move |u| {
            match u.win.window().take_snapshot() {
                Ok(img) => {
                    let _ = image::save_buffer(&out2, img.as_bytes(), img.width(), img.height(), image::ExtendedColorType::Rgba8);
                }
                Err(e) => eprintln!("snapshot: {e}"),
            }
            if let Some(e) = &u.ed {
                println!("{}", e.stats());
            }
            std::process::exit(0);
        })
    });
}

/// Opens the window; `open` is a board file to open first.
pub fn run(open: Option<PathBuf>) {
    let win = AppWindow::new().expect("window");
    let mut settings = store::load_settings();
    let lang = if settings.lang.is_empty() { crate::i18n::system().to_string() } else { settings.lang.clone() };
    crate::i18n::set(&lang);
    if settings.lang.is_empty() {
        settings.lang = lang;
    }
    win.global::<State>().set_version(env!("CARGO_PKG_VERSION").into());
    win.global::<State>().set_rows(model(Vec::new()));
    wire(&win);
    win.window().on_close_requested(|| {
        with(|u| u.quit());
        slint::CloseRequestResponse::KeepWindowShown
    });
    let shot = SHOT.with(|s| s.borrow().is_some());
    if !shot {
        if let Some((x, y, w, h)) = settings.win
            && w > 400
            && h > 300
        {
            win.window().set_position(slint::PhysicalPosition::new(x.max(-8), y.max(-8)));
            win.window().set_size(slint::PhysicalSize::new(w, h));
        }
        if settings.maximized {
            win.window().set_maximized(true);
            win.global::<State>().set_maximized(true);
        }
    }
    let mut ui = Ui {
        win,
        ed: None,
        ed_serial: 0,
        settings,
        grid_w: 1180.0,
        search: String::new(),
        thumbs: HashMap::new(),
        thumbs_loading: HashSet::new(),
        target: String::new(),
        chart: None,
        release: None,
        toast_seq: 0,
        saving: false,
        thumb_due: false,
        last_thumb: Instant::now(),
        no_save: shot,
        timers: Vec::new(),
    };
    ui.apply_look();
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_millis(700), || with(|u| u.tick()));
    ui.timers.push(t);
    // The laser's trail fades.
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_millis(30), || {
        with(|u| {
            if let Some(e) = u.ed.as_mut()
                && e.opts.tool == "laser"
            {
                e.update_laser(&u.win);
            }
        })
    });
    ui.timers.push(t);
    UI.with(|c| *c.borrow_mut() = Some(ui));

    // Text shaping and fonts load once, off the UI thread.
    std::thread::spawn(crate::board::text::warm_up);

    if shot {
        slint::Timer::single_shot(Duration::from_millis(50), take_shot);
    } else {
        with(|u| {
            let _ = u.win.show();
        });
        slint::Timer::single_shot(Duration::from_millis(60), || with(|u| u.grab_hwnd()));
        // DWS Whiteboard's boards, copied in once.
        with(|u| {
            if !u.settings.imported_old {
                u.settings.imported_old = true;
                u.save_settings();
                spawn(store::import_old_boards, |u, n| {
                    if n > 0 {
                        u.refresh_home();
                        u.toast(&crate::trf!("{} boards from DWS Whiteboard were added", n));
                    }
                });
            }
            // Updates: once a day.
            if u.settings.auto_update && now_ms() - u.settings.last_update_check > 86_400_000 {
                slint::Timer::single_shot(Duration::from_secs(8), || with(|u| u.check_update(false)));
            }
        });
        if let Some(p) = open {
            with(move |u| u.open_file(&p));
        }
        crate::single_instance::listen(|| {
            let _ = slint::invoke_from_event_loop(|| {
                with(|u| {
                    unsafe {
                        use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
                        let h = windows::Win32::Foundation::HWND(MAIN_HWND.load(std::sync::atomic::Ordering::Relaxed) as _);
                        if IsIconic(h).as_bool() {
                            let _ = ShowWindow(h, SW_RESTORE);
                        }
                        let _ = SetForegroundWindow(h);
                    }
                    for p in crate::single_instance::take_files() {
                        u.open_file(&p);
                    }
                })
            });
        });
    }
    let _ = slint::run_event_loop_until_quit();
}
