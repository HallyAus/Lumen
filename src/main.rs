#![windows_subsystem = "windows"]
mod catalog;
mod chrome;
mod depot;
mod icons;
mod mesh;
mod peek;
mod preview;
mod shell;
mod style;
mod timing;
mod top;
mod tree;
mod viewer;
mod views;
use catalog::{basename, home, Pane};
use depot::Depot;
use egui::{Context, Key, ViewportCommand};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT},
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::WM_KEYDOWN,
    },
};

// Winit suppresses Ctrl+V when the clipboard has only CF_HDROP. Remember
// the command for this window only, leaving ordinary text paste to egui.
static FILE_PASTE: AtomicBool = AtomicBool::new(false);
unsafe extern "system" fn paste_shortcut(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if m == WM_KEYDOWN
        && (l.0 & (1 << 30)) == 0
        && ((w.0 == 0x56 && GetKeyState(VK_CONTROL.0 as i32) < 0)
            || (w.0 == 0x2d && GetKeyState(VK_SHIFT.0 as i32) < 0))
    {
        FILE_PASTE.store(true, Ordering::Relaxed);
    }
    DefSubclassProc(h, m, w, l)
}
fn settings_file() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(home)
        .join("Lumen")
        .join("preferences.json")
}
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    dark: bool,
    hidden: bool,
    grid: bool,
    sidebar: bool,
    preview: bool,
    pins: Vec<PathBuf>,
    start: Option<PathBuf>,
    width: f32,
    compact: bool,
    manual_preview: bool,
    thumbnails: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: false,
            hidden: false,
            grid: false,
            sidebar: true,
            preview: true,
            pins: vec![],
            start: None,
            width: 0.,
            compact: false,
            manual_preview: false,
            thumbnails: false,
        }
    }
}
impl Settings {
    fn read() -> Self {
        fs::read(settings_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    fn save(&self) -> Result<(), String> {
        let file = settings_file();
        let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
        fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?,
        )
        .and_then(|_| fs::rename(tmp, file))
        .map_err(|e| e.to_string())
    }
}
#[derive(Default)]
enum Action {
    #[default]
    None,
    Go(PathBuf),
    Open,
    OpenWith,
    Reveal,
    Properties,
    Menu,
    Terminal,
    NewFolder,
    Rename,
    Delete,
    Copy(bool),
    Paste,
    CopyPath,
    Drag(Vec<PathBuf>),
    Tab(PathBuf),
    Close(usize),
    Switch(usize),
    Split,
    Transfer(Vec<PathBuf>, PathBuf),
    TogglePreview,
    Quick,
    Pin(PathBuf),
    Theme,
    Hidden,
    Help,
    Settings,
    Window,
    Companion,
    NewText,
}
enum Dialog {
    Input {
        rename: Option<PathBuf>,
        dir: PathBuf,
        value: String,
        first: bool,
        text: bool,
    },
    Recycle(Vec<PathBuf>),
    Transfer(Vec<PathBuf>, PathBuf),
    Help,
    Settings,
    Error(String),
}
struct Done {
    res: Result<(), String>,
    refresh: bool,
    message: String,
    select: Option<PathBuf>,
}
struct App {
    prefs: Settings,
    places: Vec<(&'static str, PathBuf)>,
    drives: Vec<(PathBuf, Option<(u64, u64)>)>,
    tabs: Vec<Pane>,
    left: usize,
    right: Option<usize>,
    active: usize,
    depot: Depot,
    view: viewer::Viewer,
    quick: bool,
    peek: bool,
    dialog: Option<Dialog>,
    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
    busy: usize,
    notice: Option<(String, Instant)>,
    logo: egui::TextureHandle,
    custom_frame: bool,
    tree: tree::Tree,
    timing: Option<timing::Timing>,
    snapshot: Option<PathBuf>,
    snap_time: Instant,
    snap_sent: bool,
    started: Instant,
    drag: Option<Vec<PathBuf>>,
    typeahead: String,
    last_type: Instant,
}
fn icon() -> egui::IconData {
    let i = image::load_from_memory(include_bytes!("../assets/Lumen.png"))
        .unwrap()
        .into_rgba8();
    egui::IconData {
        width: i.width(),
        height: i.height(),
        rgba: i.into_raw(),
    }
}
impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        prefs: Settings,
        path: PathBuf,
        peek: bool,
        quick: bool,
        snapshot: Option<PathBuf>,
    ) -> Self {
        let ctx = &cc.egui_ctx;
        style::fonts(ctx);
        style::theme(ctx, prefs.dark);
        let mut custom_frame = false;
        if let Ok(h) = cc.window_handle() {
            if let RawWindowHandle::Win32(w) = h.as_raw() {
                unsafe {
                    custom_frame = chrome::install(HWND(w.hwnd.get() as *mut _));
                    if !custom_frame {
                        ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
                    }
                    let _ = SetWindowSubclass(
                        HWND(w.hwnd.get() as *mut _),
                        Some(paste_shortcut),
                        121,
                        0,
                    );
                }
            }
        }
        let path = std::path::absolute(&path).unwrap_or(path);
        let file = path.is_file();
        let mut pane = Pane::new(
            if file {
                path.parent().unwrap().into()
            } else {
                path.clone()
            },
            prefs.grid,
        );
        if file {
            // An explicit file should start decoding before a large parent directory finishes listing.
            if let Ok(m) = fs::symlink_metadata(&path) {
                pane.items.push(catalog::Entry::from(path.clone(), m));
                pane.select(0, false, false);
                pane.immediate = true;
            }
            pane.wanted.push(path)
        }
        let (tx, rx) = mpsc::channel();
        let logo = ctx.load_texture(
            "Lumen",
            egui::ColorImage::from_rgba_unmultiplied([256, 256], &icon().rgba),
            egui::TextureOptions::LINEAR,
        );
        let now = Instant::now();
        let places = catalog::places();
        icons::start(ctx.clone(), places.clone());
        Self {
            custom_frame,
            tree: tree::Tree::default(),
            prefs,
            places,
            drives: catalog::drives(),
            tabs: vec![pane],
            left: 0,
            right: None,
            active: 0,
            depot: Depot::new(ctx),
            view: viewer::Viewer::default(),
            quick: quick || peek,
            peek,
            dialog: None,
            tx,
            rx,
            busy: 0,
            notice: None,
            logo,
            timing: None,
            snapshot,
            snap_time: now,
            snap_sent: false,
            started: now,
            drag: None,
            typeahead: String::new(),
            last_type: now,
        }
    }
    fn p(&self) -> &Pane {
        &self.tabs[self.active]
    }
    fn pm(&mut self) -> &mut Pane {
        &mut self.tabs[self.active]
    }
    fn message(&mut self, s: impl Into<String>) {
        self.notice = Some((s.into(), Instant::now() + Duration::from_secs(4)))
    }
    fn save(&mut self) {
        if self.snapshot.is_none() && self.timing.is_none() {
            if let Err(err) = self.prefs.save() {
                self.message(err)
            }
        }
    }
    fn tab(&mut self, path: PathBuf) {
        let i = self.tabs.len();
        self.tabs.push(Pane::new(path, self.prefs.grid));
        self.switch(i);
    }
    fn switch(&mut self, i: usize) {
        if i != self.left && Some(i) != self.right {
            if Some(self.active) == self.right {
                self.right = Some(i)
            } else {
                self.left = i
            }
        }
        self.active = i;
        self.typeahead.clear();
    }
    fn close(&mut self, i: usize, ctx: &Context) {
        if self.tabs.len() == 1 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if Some(i) == self.right {
            self.right = None;
            self.active = self.left
        }
        if i == self.left {
            self.left = self.right.take().unwrap_or(if i == 0 { 1 } else { i - 1 });
            self.active = self.left
        }
        self.tabs.remove(i);
        for n in [&mut self.active, &mut self.left]
            .into_iter()
            .chain(self.right.iter_mut())
        {
            if *n > i {
                *n -= 1
            }
        }
    }
    fn background<F>(
        &mut self,
        ctx: &Context,
        refresh: bool,
        message: impl Into<String>,
        select: Option<PathBuf>,
        f: F,
    ) where
        F: FnOnce() -> Result<(), String> + Send + 'static,
    {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let message = message.into();
        self.busy += 1;
        std::thread::spawn(move || {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
                .unwrap_or_else(|_| Err("Windows did not complete this operation.".into()));
            let _ = tx.send(Done {
                res,
                refresh,
                message,
                select,
            });
            ctx.request_repaint();
        });
    }
    fn action(&mut self, ctx: &Context, a: Action) {
        use Action::*;
        if matches!(a, None) {
            return;
        }
        ctx.request_repaint();
        if self.busy > 0
            && matches!(
                a,
                Copy(_)
                    | CopyPath
                    | Paste
                    | Delete
                    | Rename
                    | Menu
                    | Drag(_)
                    | Transfer(..)
                    | NewFolder
                    | NewText
            )
        {
            self.message("Wait for the current file operation to finish");
            return;
        }
        let folder = self.p().path.clone();
        match a {
            None => {}
            Go(p) => self.pm().go(p),
            Open | OpenWith | Reveal | Properties | Menu => {
                let Some(e) = self.p().entry() else { return };
                let path = e.path.clone();
                if e.folder && matches!(a, Open) {
                    self.pm().go(path);
                    self.quick = false;
                    self.peek = false;
                    return;
                }
                let f = match a {
                    Open => shell::open,
                    OpenWith => shell::open_with,
                    Reveal => shell::reveal,
                    Properties => shell::properties,
                    _ => shell::context_menu,
                };
                self.background(ctx, matches!(a, Menu), "", Option::None, move || f(&path))
            }
            Terminal => self.background(ctx, false, "", Option::None, move || {
                shell::terminal(&folder)
            }),
            NewFolder | Rename | NewText => {
                let rename = if matches!(a, Rename) {
                    if self.p().selected.len() != 1 {
                        return;
                    }
                    self.p().entry().map(|e| e.path.clone())
                } else {
                    Option::None
                };
                let text = matches!(a, NewText);
                let value = rename.as_deref().map(basename).unwrap_or_else(|| {
                    if text {
                        "New file.txt".into()
                    } else {
                        "New folder".into()
                    }
                });
                self.dialog = Some(Dialog::Input {
                    rename,
                    dir: folder,
                    value,
                    first: true,
                    text,
                })
            }
            Delete => {
                let files = self.p().paths();
                if !files.is_empty() {
                    self.dialog = Some(Dialog::Recycle(files))
                }
            }
            Copy(cut) => {
                let files = self.p().paths();
                if !files.is_empty() {
                    self.background(
                        ctx,
                        false,
                        format!(
                            "{} items ready to {}",
                            files.len(),
                            if cut { "move" } else { "paste" }
                        ),
                        Option::None,
                        move || shell::clipboard(&files, cut),
                    )
                }
            }
            Paste => self.background(ctx, true, "Paste finished", Option::None, move || {
                shell::paste(&folder)
            }),
            CopyPath => {
                let files = self.p().paths();
                ctx.copy_text(if files.is_empty() {
                    folder.display().to_string()
                } else {
                    files
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join("\r\n")
                });
                self.message("Path copied");
            }
            Window | Companion => {
                let r = std::env::current_exe().and_then(|exe| {
                    Command::new(exe)
                        .arg(if matches!(a, Companion) {
                            PathBuf::from("--companion")
                        } else {
                            folder
                        })
                        .spawn()
                });
                if let Err(e) = r {
                    self.message(e.to_string())
                }
            }
            Drag(paths) => {
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                }
                self.background(ctx, true, "", Option::None, move || shell::drag(&paths))
            }
            Tab(p) => self.tab(p),
            Close(i) => self.close(i, ctx),
            Switch(i) => self.switch(i),
            Split => {
                if self.right.is_some() {
                    self.left = self.active;
                    self.right = Option::None
                } else {
                    let next = (self.left + 1) % self.tabs.len();
                    if next == self.left {
                        self.right = Some(self.tabs.len());
                        self.tabs.push(Pane::new(folder, self.prefs.grid))
                    } else {
                        self.right = Some(next)
                    }
                }
            }
            Transfer(v, d) => {
                if !v.is_empty() {
                    self.dialog = Some(Dialog::Transfer(v, d))
                }
            }
            TogglePreview => {
                self.prefs.preview = !self.prefs.preview;
                self.save()
            }
            Quick => {
                if self.peek {
                    ctx.send_viewport_cmd(ViewportCommand::Close)
                } else if self.quick {
                    self.quick = false
                } else {
                    if self.p().current.is_none() {
                        self.pm().step(1, false)
                    }
                    self.quick = self.p().current.is_some()
                }
            }
            Pin(p) => {
                if self.prefs.pins.contains(&p) {
                    self.prefs.pins.retain(|v| v != &p)
                } else {
                    self.prefs.pins.push(p)
                }
                self.save()
            }
            Theme => {
                self.prefs.dark = !self.prefs.dark;
                style::theme(ctx, self.prefs.dark);
                self.save()
            }
            Hidden => {
                self.prefs.hidden = !self.prefs.hidden;
                self.tree.invalidate();
                for p in &mut self.tabs {
                    p.reload()
                }
                self.save()
            }
            Help => self.dialog = Some(Dialog::Help),
            Settings => self.dialog = Some(Dialog::Settings),
        }
    }
    fn keyboard(&mut self, ctx: &Context) {
        use egui::PointerButton;
        use Action::*;
        let paste = FILE_PASTE.swap(false, Ordering::Relaxed);
        if self.dialog.is_some()
            || egui::Popup::is_any_open(ctx)
            || ctx.wants_keyboard_input()
            || !ctx.input(|i| i.focused)
        {
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Tab)) {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        }
        let label_selected = ctx
            .plugin::<egui::text_selection::LabelSelectionState>()
            .lock()
            .has_selection();
        if label_selected && !self.quick {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                ctx.plugin::<egui::text_selection::LabelSelectionState>()
                    .lock()
                    .clear_selection();
            }
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::F11)) && !self.quick {
            let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!full));
            return;
        }
        let a = ctx.input(|i| {
            let k = |key| i.key_pressed(key);
            let m = i.modifiers;
            if self.quick {
                if k(Key::Escape) || k(Key::Space) {
                    return Quick;
                }
                if k(Key::ArrowDown) || k(Key::ArrowRight) {
                    self.pm().step(1, false)
                }
                if k(Key::ArrowUp) || k(Key::ArrowLeft) {
                    self.pm().step(-1, false)
                }
                if k(Key::Enter) {
                    return Open;
                }
                return None;
            }
            if k(Key::F1) {
                return Help;
            }
            if k(Key::F2) {
                return Rename;
            }
            if k(Key::F5) {
                self.pm().reload();
                self.drives = catalog::drives();
                self.tree.invalidate();
                self.depot.clear();
                return None;
            }
            if k(Key::F6) || k(Key::F4) || (m.ctrl && k(Key::L)) || (m.alt && k(Key::D)) {
                self.pm().editing = true;
                self.pm().focus_address = true;
                return None;
            }
            if k(Key::F3) || (m.ctrl && k(Key::F)) {
                self.pm().focus_search = true;
                return None;
            }
            if k(Key::F9) {
                return Split;
            }

            if k(Key::Escape) {
                if !self.p().query.is_empty() {
                    self.pm().clear_query()
                } else {
                    self.pm().clear_selection()
                }
                return None;
            }
            if (m.alt && k(Key::ArrowLeft)) || i.pointer.button_clicked(PointerButton::Extra1) {
                self.pm().history(true);
                return None;
            }
            if (m.alt && k(Key::ArrowRight)) || i.pointer.button_clicked(PointerButton::Extra2) {
                self.pm().history(false);
                return None;
            }
            if k(Key::Backspace) || (m.alt && k(Key::ArrowUp)) {
                if let Some(p) = self.p().path.parent() {
                    return Go(p.to_owned());
                }
            }
            if m.alt && k(Key::P) {
                return TogglePreview;
            }
            if m.alt && k(Key::Enter) {
                return Properties;
            }
            if m.ctrl && m.shift && k(Key::C) {
                return CopyPath;
            }
            for e in &i.events {
                match e {
                    egui::Event::Copy if m.shift => return CopyPath,
                    egui::Event::Copy => return Copy(false),
                    egui::Event::Cut if m.shift && !m.ctrl => return Delete,
                    egui::Event::Cut => return Copy(true),
                    egui::Event::Paste(_) => return Paste,
                    _ => {}
                }
            }
            if paste {
                return Paste;
            }
            if m.ctrl {
                if k(Key::N) {
                    return if m.shift { NewFolder } else { Window };
                }
                if k(Key::T) {
                    return Tab(self.p().path.clone());
                }
                if k(Key::W) {
                    return Close(self.active);
                }
                if k(Key::Tab) {
                    return Switch(
                        (self.active + if m.shift { self.tabs.len() - 1 } else { 1 })
                            % self.tabs.len(),
                    );
                }
                if k(Key::A) {
                    let p = self.pm();
                    p.selected = (0..p.items.len()).collect();
                    p.current = p.selected.first().copied()
                }
                if k(Key::H) {
                    return Hidden;
                }
                if k(Key::D) {
                    return Pin(self.p().path.clone());
                }
                if k(Key::B) {
                    self.prefs.sidebar = !self.prefs.sidebar;
                    self.save()
                }
                if k(Key::Num1) || k(Key::Num2) {
                    self.pm().grid = k(Key::Num2);
                    self.pm().scroll = true;
                    self.prefs.grid = self.p().grid;
                    self.save()
                }
                return None;
            }
            if k(Key::Tab) {
                if let Some(r) = self.right {
                    self.active = if self.active == r { self.left } else { r }
                }
                return None;
            }
            if k(Key::Delete) {
                return Delete;
            }
            if k(Key::Space) {
                return Quick;
            }
            if k(Key::Enter) {
                return Open;
            }
            let step = if self.p().grid {
                self.p().columns.max(1) as isize
            } else {
                1
            };
            for (key, delta) in [
                (Key::ArrowUp, -step),
                (Key::ArrowDown, step),
                (Key::ArrowRight, 1),
                (Key::ArrowLeft, -1),
                (Key::PageDown, step * 10),
                (Key::PageUp, -step * 10),
                (Key::Home, -isize::MAX),
                (Key::End, isize::MAX),
            ] {
                if k(key) {
                    if key == Key::End && self.p().current.is_none() {
                        self.pm().step(1, false)
                    }
                    self.pm().step(delta, m.shift);
                    return None;
                }
            }
            if !m.alt {
                for e in &i.events {
                    if let egui::Event::Text(s) = e {
                        if s.trim().is_empty() {
                            continue;
                        }
                        if self.last_type.elapsed() > Duration::from_millis(850) {
                            self.typeahead.clear()
                        }
                        self.last_type = Instant::now();
                        self.typeahead.push_str(&s.to_lowercase());
                        if let Some(j) = self.p().find_prefix(&self.typeahead) {
                            self.pm().select(j, false, false);
                            self.pm().scroll = true
                        }
                    }
                }
            }
            None
        });
        self.action(ctx, a);
    }
    fn process(&mut self, ctx: &Context) {
        while let Ok(done) = self.rx.try_recv() {
            self.busy -= 1;
            let succeeded = done.res.is_ok();
            if let Err(e) = done.res {
                self.dialog = Some(Dialog::Error(e))
            } else if !done.message.is_empty() {
                self.message(done.message)
            }
            if done.refresh {
                self.depot.clear();
                self.tree.invalidate();
                for p in &mut self.tabs {
                    p.reload();
                    if let Some(new) = &done.select {
                        if succeeded && new.parent() == Some(p.path.as_path()) {
                            p.wanted = vec![new.clone()];
                        }
                    }
                }
            }
        }
        if let Some((_, t)) = &self.notice {
            if Instant::now() >= *t {
                self.notice = None
            } else {
                ctx.request_repaint_after(t.saturating_duration_since(Instant::now()))
            }
        }
        for i in [Some(self.left), self.right].into_iter().flatten() {
            self.tabs[i].poll(ctx, self.prefs.hidden)
        }
        if self.quick && !self.p().loading() && self.p().entry().is_none() {
            self.quick = false;
            self.peek = false;
        }
        self.depot.poll(ctx);
    }
    fn snapshot(&mut self, ctx: &Context) {
        if let Some(path) = &self.snapshot {
            if !self.snap_sent
                && ((!self.p().loading() && self.snap_time.elapsed() > Duration::from_millis(1650))
                    || self.started.elapsed() > Duration::from_secs(10))
            {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
                self.snap_sent = true;
            }
            let received = ctx.input(|i| {
                for e in &i.events {
                    if let egui::Event::Screenshot { image, .. } = e {
                        let bytes: Vec<u8> =
                            image.pixels.iter().flat_map(|c| c.to_array()).collect();
                        if let Ok(mut f) = fs::File::create_new(path) {
                            let _ = image::write_buffer_with_format(
                                &mut f,
                                &bytes,
                                image.width() as u32,
                                image.height() as u32,
                                image::ColorType::Rgba8,
                                image::ImageFormat::Png,
                            );
                        }
                        return true;
                    }
                }
                false
            });
            if received {
                if let Ok(mut out) = fs::File::create_new(path.with_extension("renderer.txt")) {
                    use std::io::Write;
                    let _ = writeln!(out, "{}", mesh::gpu_info());
                }
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.process(ctx);
        self.keyboard(ctx);
        let palette = style::Palette::new(self.prefs.dark);
        let mut action = Action::None;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(palette.bg))
            .show(ctx, |ui| {
                if self.quick {
                    self.viewer(ui, palette, ui.max_rect(), true, &mut action)
                } else {
                    self.explorer(ui, palette, &mut action)
                }
            });
        if self.dialog.is_none() && !self.quick {
            let files = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|v| v.path.clone())
                    .collect::<Vec<_>>()
            });
            if !files.is_empty() && !matches!(action, Action::Transfer(..)) {
                action = Action::Transfer(files, self.p().path.clone());
            }
        }
        if self.dialog.is_none() {
            self.action(ctx, action)
        }
        self.dialogs(ctx);
        if self.busy > 0 && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.message("Waiting for Windows to finish the file operation")
        }
        if self.drag.is_some()
            && ctx.input(|i| i.pointer.any_released() || i.key_pressed(Key::Escape))
        {
            self.drag = None;
        }
        if let Some(timing) = self.timing.as_mut() {
            timing.update(ctx, &mut self.tabs[self.active], &mut self.depot);
        }
        self.snapshot(ctx);
        mesh::prune(_frame.gl().map(|g| g.as_ref()));
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        mesh::shutdown(gl);
    }
}
fn main() -> eframe::Result {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--companion")
    {
        peek::run();
        return Ok(());
    }
    let mut prefs = Settings::read();
    let mut path = None;
    let mut peek = false;
    let mut quick = false;
    let mut snapshot = None;
    let mut benchmark = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--peek") => peek = true,
            Some("--quick") => quick = true,
            Some("--benchmark") => benchmark = args.next().map(PathBuf::from),
            Some("--snapshot") => snapshot = args.next().map(PathBuf::from),
            Some("--dark") => prefs.dark = true,
            Some("--light") => prefs.dark = false,
            Some("--grid") => prefs.grid = true,
            Some("--thumbnails") => prefs.thumbnails = true,
            Some("--manual") => prefs.manual_preview = true,
            Some("--list") => prefs.grid = false,
            _ => path = Some(PathBuf::from(arg)),
        }
    }
    if benchmark.is_some() {
        prefs = Settings::default();
        peek = false;
        quick = false;
        snapshot = None;
    }
    let path = path.or_else(|| prefs.start.clone()).unwrap_or_else(home);
    let viewport = egui::ViewportBuilder::default()
        .with_title(if peek {
            "Lumen   ·   Quick preview"
        } else {
            "Lumen   ·   File manager"
        })
        .with_decorations(false)
        .with_icon(icon())
        .with_inner_size(if peek { [960., 720.] } else { [1350., 850.] })
        .with_min_inner_size(if peek { [480., 360.] } else { [740., 480.] })
        .with_drag_and_drop(true);
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        // This is a reactive UI. Submit a new selection as soon as the worker
        // wakes us, without waiting another refresh interval between stages.
        vsync: false,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Lumen",
        options,
        Box::new(move |cc| {
            let mut app = App::new(cc, prefs, path, peek, quick, snapshot);
            app.timing = benchmark.map(timing::Timing::new);
            Ok(Box::new(app))
        }),
    )
}
#[cfg(test)]
mod ui_tests;
