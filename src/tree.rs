//! Navigation pane. Expanding an arrow enumerates only that level. Following
//! a path does not crawl its ancestors or open the contents of any files.
use crate::{
    catalog::{self, basename},
    icons,
    style::*,
    Action, App,
};
use egui::*;
use egui_phosphor::regular as ic;
use std::{
    collections::{HashMap, HashSet},
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::mpsc,
};

enum Branch {
    Pending(mpsc::Receiver<Result<Vec<PathBuf>, String>>),
    Ready(Result<Vec<PathBuf>, String>),
}
#[derive(Default)]
pub struct Tree {
    open: HashSet<PathBuf>,
    data: HashMap<PathBuf, Branch>,
    hide_pc: bool,
    hide_quick: bool,
}
impl Tree {
    pub fn invalidate(&mut self) {
        self.data.clear();
        self.open.clear()
    }
    fn change(&mut self, path: PathBuf, hidden: bool, ctx: &Context) {
        if self.open.remove(&path) {
            self.data.remove(&path);
            return;
        }
        if self.open.len() >= 64 {
            self.invalidate()
        }
        self.open.insert(path.clone());
        let (tx, rx) = mpsc::channel();
        self.data.insert(path.clone(), Branch::Pending(rx));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let entries = fs::read_dir(path)
                .map(|iter| {
                    let mut paths = iter
                        .flatten()
                        .filter(|e| {
                            e.metadata().is_ok_and(|m| {
                                m.is_dir() && (hidden || m.file_attributes() & 6 == 0)
                            })
                        })
                        .take(301)
                        .map(|e| e.path())
                        .collect::<Vec<_>>();
                    paths.sort_by_cached_key(|p| basename(p).to_lowercase());
                    paths
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(entries);
            ctx.request_repaint()
        });
    }
    fn poll(&mut self) {
        for value in self.data.values_mut() {
            if let Branch::Pending(rx) = value {
                match rx.try_recv() {
                    Ok(list) => *value = Branch::Ready(list),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        *value = Branch::Ready(Err("Could not list folders".into()))
                    }
                    Err(_) => {}
                }
            }
        }
    }
}
struct Nav<'a> {
    ui: &'a mut Ui,
    t: Palette,
    selected: &'a Path,
    go: &'a mut Action,
    tree: &'a Tree,
    expand: Option<PathBuf>,
    drag: &'a Option<Vec<PathBuf>>,
    pins: &'a [PathBuf],
}
impl Nav<'_> {
    fn row(
        &mut self,
        path: &Path,
        title: &str,
        icon: &str,
        depth: usize,
        expandable: bool,
        tip: Option<&str>,
    ) {
        let ui = &mut *self.ui;
        let t = self.t;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 31.), Sense::hover());
        let left = r.left() + ((depth as f32) * 14.).min(r.width() - 120.);
        let arrow = rect(left, r.top(), 20., 31.);
        let open = self.tree.open.contains(path);
        let text_r = rect(left + 20., r.top(), r.right() - left - 20., 31.);
        let res = ui.interact(
            if expandable { text_r } else { r },
            ui.next_auto_id().with("tree entry"),
            Sense::click(),
        );
        let selected = path == self.selected;
        if selected || res.hovered() {
            ui.painter()
                .rect_filled(r, 4., if selected { t.active } else { t.hover });
        }
        if selected {
            ui.painter()
                .rect_filled(rect(r.left(), r.top() + 7., 3., 17.), 2., t.accent);
        }
        if expandable {
            let control = ui
                .interact(arrow, res.id.with("expand"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if control.hovered() {
                ui.painter()
                    .rect_filled(arrow.shrink2(vec2(1., 5.)), 4., t.line);
            }
            center(
                ui,
                arrow,
                if open {
                    ic::CARET_DOWN
                } else {
                    ic::CARET_RIGHT
                },
                12.,
                t.muted,
            );
            if control.clicked() {
                self.expand = Some(path.to_path_buf())
            }
            control.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Button,
                    true,
                    if open { "Collapse" } else { "Expand" },
                )
            });
        }
        let ir = rect(left + 22., r.top() + 6., 19., 19.);
        if icon == "Home" {
            center(ui, ir.expand(1.), ic::HOUSE, 19., t.accent)
        } else if !icons::paint(ui, ir, icon) {
            if icon == "fixed" || icon == "share" {
                center(ui, ir, ic::HARD_DRIVE, 17., t.soft)
            } else {
                folder(ui, ir.shrink(1.))
            }
        }
        let pinned = self.pins.iter().any(|pin| pin == path) && !expandable;
        text(
            ui,
            rect(
                left + 50.,
                r.top(),
                r.right() - left - if pinned { 72. } else { 54. },
                31.,
            ),
            title,
            font(13.5),
            t.text,
        );
        if pinned {
            center(
                ui,
                rect(r.right() - 21., r.top(), 19., 31.),
                ic::PUSH_PIN,
                13.,
                t.muted,
            )
        }
        res.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, title)
        });
        if res.clicked() {
            *self.go = Action::Go(path.to_owned())
        }
        if res.middle_clicked() {
            *self.go = Action::Tab(path.to_owned())
        }
        if let Some(v) = self.drag {
            if res.contains_pointer() && ui.input(|i| i.pointer.any_released()) {
                *self.go = Action::Transfer(v.clone(), path.to_owned())
            }
        }
        res.context_menu(|ui| {
            if ui.button("Open in new tab").clicked() {
                *self.go = Action::Tab(path.to_owned());
                ui.close()
            }
            if ui
                .button(if self.pins.iter().any(|v| v == path) {
                    "Unpin from Quick access"
                } else {
                    "Pin to Quick access"
                })
                .clicked()
            {
                *self.go = Action::Pin(path.to_owned());
                ui.close()
            }
        });
        res.on_hover_text(
            tip.map(str::to_owned)
                .unwrap_or_else(|| path.display().to_string()),
        );
        if !expandable || !open || depth > 36 {
            return;
        }
        match self.tree.data.get(path) {
            Some(Branch::Ready(Ok(v))) => {
                for p in v.iter().take(300) {
                    self.row(p, &basename(p), "dir", depth + 1, true, None)
                }
                if v.is_empty() {
                    self.note("No subfolders", left + 35.)
                }
                if v.len() > 300 {
                    self.note("First 300 folders", left + 35.)
                }
            }
            Some(Branch::Ready(Err(_))) => self.note("Unavailable", left + 35.),
            _ => self.note("Loading…", left + 35.),
        }
    }
    fn note(&mut self, s: &str, x: f32) {
        let (rr, _) = self
            .ui
            .allocate_exact_size(vec2(self.ui.available_width(), 24.), Sense::hover());
        text(
            self.ui,
            rect(x, rr.top(), rr.right() - x, 24.),
            s,
            font(12.),
            self.t.muted,
        );
    }
    fn section(&mut self, title: &str, name: &str, ico: &str, closed: bool) -> bool {
        let ui = &mut *self.ui;
        ui.add_space(7.);
        let (div, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
        line(ui, div.shrink2(vec2(7., 0.)), self.t.line);
        ui.add_space(5.);
        let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), 31.), Sense::click());
        if res.hovered() {
            ui.painter().rect_filled(r, 4., self.t.hover);
        }
        center(
            ui,
            rect(r.left(), r.top(), 20., 31.),
            if closed {
                ic::CARET_RIGHT
            } else {
                ic::CARET_DOWN
            },
            12.,
            self.t.muted,
        );
        let ir = rect(r.left() + 22., r.top() + 6., 19., 19.);
        if !icons::paint(ui, ir, name) {
            center(ui, ir, ico, 18., self.t.accent)
        }
        text(
            ui,
            rect(r.left() + 50., r.top(), r.width() - 53., 31.),
            title,
            bold(13.5),
            self.t.text,
        );
        res.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, title));
        res.clicked()
    }
}
impl App {
    pub fn sidebar(&mut self, ui: &mut Ui, t: Palette, r: Rect, a: &mut Action) {
        line(
            ui,
            r,
            if self.prefs.dark {
                rgb(0x1d1d1d)
            } else {
                rgb(0xf9fafb)
            },
        );
        let mut inner = child(ui, "sidebar", r.shrink2(vec2(5., 7.)));
        self.tree.poll();
        let selected = &self.tabs[self.active].path;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut inner, |ui| {
                ui.spacing_mut().item_spacing.y = 1.;
                let mut n = Nav {
                    ui,
                    t,
                    tree: &self.tree,
                    selected,
                    go: a,
                    expand: None,
                    drag: &self.drag,
                    pins: &self.prefs.pins,
                };
                let home = catalog::home();
                n.row(&home, "Home", "Home", 0, false, None);
                let quick = n.section("Quick access", "quick", ic::STAR, self.tree.hide_quick);
                if !self.tree.hide_quick {
                    for (name, path) in &self.places {
                        if *name != "Home" {
                            n.row(path, name, name, 1, false, None)
                        }
                    }
                    for p in &self.prefs.pins {
                        if !self.places.iter().any(|(_, x)| x == p) {
                            n.row(p, &basename(p), "dir", 1, false, None)
                        }
                    }
                }
                let pc = n.section("This PC", "This PC", ic::DESKTOP, self.tree.hide_pc);
                if !self.tree.hide_pc {
                    for (drive, space) in &self.drives {
                        let letter = drive
                            .display()
                            .to_string()
                            .trim_end_matches('\\')
                            .to_string();
                        let title = if space.is_some() {
                            format!("Local Disk ({letter})")
                        } else {
                            format!("Drive ({letter})")
                        };
                        let detail = space.map(|(free, total)| {
                            format!("{} free of {}", catalog::size(free), catalog::size(total))
                        });
                        n.row(
                            drive,
                            &title,
                            if space.is_some() { "fixed" } else { "share" },
                            1,
                            true,
                            detail.as_deref(),
                        );
                    }
                }
                let expand = n.expand;
                if quick {
                    self.tree.hide_quick ^= true
                }
                if pc {
                    self.tree.hide_pc ^= true
                }
                if let Some(path) = expand {
                    self.tree.change(path, self.prefs.hidden, ui.ctx())
                }
            });
    }
}
