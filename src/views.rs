use super::{
    catalog::{self, basename, date, size, Pane, Sort},
    depot::{Content, Depot, Key as Asset},
    style::*,
    Action, App, Dialog,
};
use egui::*;
use egui_phosphor::regular as ic;
use std::path::PathBuf;

impl App {
    pub fn explorer(&mut self, ui: &mut Ui, t: Palette, a: &mut Action) {
        let b = ui.max_rect();
        let h = b.height();
        let w = b.width();
        let split = self.right.is_some();
        let side = if self.prefs.sidebar && w >= 860. {
            (w * 0.158).clamp(181., 246.)
        } else {
            0.
        };
        let top = crate::top::TITLE;
        let nav = crate::top::ADDRESS;
        let status = 28.;
        let min_files = if split { 540. } else { 339. };
        let desired = if self.prefs.width < 1. || self.prefs.width == 365. {
            ((w - side) * 0.405).clamp(360., 880.)
        } else {
            self.prefs.width
        };
        let preview = if self.prefs.preview && w - side - min_files >= 260. {
            desired.min(w - side - min_files).max(258.)
        } else {
            0.
        };
        let right = w - preview;
        self.title_row(ui, t, a);
        let address_end = self.commands(ui, t, a);
        self.navigation(ui, t, rect(0., top, address_end, nav), a);
        let start = top + nav;
        let bottom = h - status;
        if side > 0. {
            self.sidebar(ui, t, rect(0., start, side, bottom - start), a);
            line(ui, rect(side - 1., start, 1., bottom - start), t.line);
        }
        line(ui, rect(0., start - 1., w, 1.), t.line);
        let fw = (right - side) / if split { 2. } else { 1. };
        for (pos, idx) in [Some(self.left), self.right]
            .into_iter()
            .flatten()
            .enumerate()
        {
            let mut area = rect(side + pos as f32 * fw, start, fw, bottom - start);
            let is_active = self.active == idx;
            if pos > 0 {
                line(ui, rect(area.left(), start, 1., area.height()), t.line);
                area.min.x += 1.
            }
            if split {
                let head = rect(area.left(), start, area.width(), 37.);
                let on = ui.interact(head, Id::new(("focus", idx)), Sense::click());
                line(ui, head, if is_active { t.active } else { t.rail });
                center(
                    ui,
                    rect(head.left() + 8., start, 25., 37.),
                    ic::FOLDER_OPEN,
                    17.,
                    if is_active { t.accent } else { t.muted },
                );
                text(
                    ui,
                    rect(head.left() + 39., start, head.width() - 74., 37.),
                    &self.tabs[idx].path.display().to_string(),
                    bold(13.),
                    if is_active { t.accent } else { t.soft },
                );
                if on.clicked() {
                    self.active = idx
                }
                if tool(
                    ui,
                    t,
                    rect(head.right() - 33., start + 4., 29., 29.),
                    ic::ARROW_UP,
                    "Parent folder",
                    false,
                    true,
                ) {
                    self.active = idx;
                    if let Some(p) = self.tabs[idx].path.parent() {
                        *a = Action::Go(p.to_owned())
                    }
                }
                area.min.y += 37.;
            }
            let hover = ui.rect_contains_pointer(area);
            if hover && ui.input(|i| i.pointer.any_pressed()) {
                self.active = idx
            }
            let target = if split {
                Some(
                    self.tabs[if idx == self.left {
                        self.right.unwrap()
                    } else {
                        self.left
                    }]
                    .path
                    .clone(),
                )
            } else {
                None
            };
            let mut inner = child(ui, ("filepane", idx), area);
            let pane = &mut self.tabs[idx];
            let drop = listing(
                &mut inner,
                t,
                pane,
                &mut self.depot,
                &mut self.drag,
                &self.prefs,
                a,
                target.as_ref(),
            );
            if hover {
                let dest = drop.unwrap_or_else(|| pane.path.clone());
                if let Some(files) = &self.drag {
                    if ui.input(|i| i.pointer.any_released()) {
                        *a = Action::Transfer(files.clone(), dest.clone());
                    } else if let Some(m) = ui.input(|i| i.pointer.hover_pos()) {
                        let layer = ui
                            .ctx()
                            .layer_painter(LayerId::new(Order::Tooltip, Id::new("drop hint")));
                        let title = format!("  {} to {}  ", files.len(), basename(&dest));
                        let galley = layer.layout_no_wrap(title, bold(14.), Color32::WHITE);
                        let r =
                            Rect::from_min_size(m + vec2(16., 12.), galley.size() + vec2(6., 10.));
                        layer.rect_filled(r, 6., rgb(0x4654cc));
                        layer.galley(r.min + vec2(3., 5.), galley, Color32::WHITE);
                    }
                }
                let files = ui.input(|i| {
                    i.raw
                        .dropped_files
                        .iter()
                        .filter_map(|v| v.path.clone())
                        .collect::<Vec<_>>()
                });
                if !files.is_empty() {
                    *a = Action::Transfer(files, dest)
                }
            }
        }
        if preview > 0. {
            self.viewer(ui, t, rect(right, start, preview, bottom - start), false, a);
            line(ui, rect(right, start, 1., bottom - start), t.line);
            let handle = ui
                .interact(
                    rect(right - 3., start, 7., bottom - start),
                    Id::new("resize"),
                    Sense::drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            if handle.dragged() {
                self.prefs.width =
                    (preview - handle.drag_delta().x).clamp(258., (w - side - min_files).max(258.))
            }
            if handle.drag_stopped() {
                self.save()
            }
            if handle.hovered() || handle.dragged() {
                line(ui, rect(right - 1., start, 2., bottom - start), t.accent)
            }
        }
        line(ui, rect(0., bottom, w, status), t.rail);
        line(ui, rect(0., bottom, w, 1.), t.line);
        let p = self.p();
        let mut s = format!(
            "{} item{}",
            p.items.len(),
            if p.items.len() == 1 { "" } else { "s" }
        );
        if !p.selected.is_empty() {
            s.push_str(&format!("     ·     {} selected", p.selected.len()));
            let sum = p
                .selected
                .iter()
                .filter_map(|&n| p.items.get(n))
                .filter(|e| !e.folder)
                .fold(0u64, |n, e| n.saturating_add(e.len));
            if sum > 0 {
                s.push_str(&format!("     ·     {}", size(sum)))
            }
        }
        if p.loading() {
            s.push_str("     ·     Loading…")
        }
        s.push_str(&format!("   {}", p.warning));
        if self.busy > 0 {
            s.push_str("     ·     Windows operation in progress")
        }
        if let Some((msg, _)) = &self.notice {
            s = msg.clone()
        }
        text(
            ui,
            rect(14., bottom, w - 207., status),
            &s,
            font(12.5),
            t.soft,
        );
        let mut x = w - 33.;
        for (glyph, tip, grid) in [
            (ic::SQUARES_FOUR, "Grid   Ctrl+2", true),
            (ic::LIST_BULLETS, "Details   Ctrl+1", false),
        ] {
            if tool(
                ui,
                t,
                rect(x, bottom + 2., 26., 24.),
                glyph,
                tip,
                self.p().grid == grid,
                true,
            ) {
                self.pm().grid = grid;
                self.pm().scroll = true;
                self.prefs.grid = grid;
                self.save();
            }
            x -= 30.;
        }
        if self.p().loading() && !self.p().query.is_empty() {
            if tool(
                ui,
                t,
                rect(x - 4., bottom + 2., 27., 24.),
                ic::PAUSE,
                "Stop search",
                false,
                true,
            ) {
                self.pm().stop()
            }
        } else {
            let s = if self.prefs.manual_preview {
                "Space to preview"
            } else if self.p().entry().is_some_and(|e| e.kind() == "Model") {
                "Space to expand"
            } else {
                ""
            };
            text(
                ui,
                rect(w - 189., bottom, 120., status),
                s,
                font(12.),
                t.muted,
            );
        }
    }
    fn navigation(&mut self, ui: &mut Ui, t: Palette, r: Rect, a: &mut Action) {
        let y = r.top() + 8.;
        let w = r.width();
        let sw = (w * 0.244).clamp(146., 370.);
        let p = self.pm();
        for (i, (icon, tip, ok)) in [
            (
                ic::ARROW_LEFT,
                "Back   Alt+Left",
                !p.back.is_empty() || !p.query.is_empty(),
            ),
            (
                ic::ARROW_RIGHT,
                "Forward   Alt+Right",
                !p.forward.is_empty(),
            ),
            (ic::ARROW_UP, "Up   Alt+Up", p.path.parent().is_some()),
            (ic::ARROW_CLOCKWISE, "Refresh   F5", true),
        ]
        .into_iter()
        .enumerate()
        {
            if tool(
                ui,
                t,
                rect(7. + i as f32 * 34., y, 31., 33.),
                icon,
                tip,
                false,
                ok,
            ) {
                match i {
                    0 => p.history(true),
                    1 => p.history(false),
                    2 => {
                        if let Some(up) = p.path.parent() {
                            *a = Action::Go(up.to_owned())
                        }
                    }
                    _ => p.reload(),
                }
            }
        }
        let address = rect(148., y, w - sw - 161., 33.);
        let search = rect(w - sw - 5., y, sw, 33.);
        let surface = if ui.visuals().dark_mode {
            rgb(0x2d2d2d)
        } else {
            rgb(0xf3f5f7)
        };
        ui.painter().rect_filled(address, 5., surface);
        ui.painter().rect_filled(search, 5., surface);
        ui.painter().rect_stroke(
            address,
            5.,
            Stroke::new(1.0f32, if p.editing { t.accent } else { t.line }),
            StrokeKind::Inside,
        );
        let offset = address.left() + 7.;
        if p.editing {
            let mut sub = child(ui, "address", address.shrink2(vec2(9., 6.)));
            let res = sub.add(
                TextEdit::singleline(&mut p.address)
                    .frame(false)
                    .desired_width(f32::INFINITY)
                    .font(font(14.)),
            );
            if p.focus_address {
                focus_all(&sub, &res, &p.address, None);
                p.focus_address = false
            }
            if res.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    let s = p.address.trim().trim_matches('"');
                    let dest = if s == "~" {
                        catalog::home()
                    } else {
                        p.path.join(s)
                    };
                    if let Ok(dest) = std::path::absolute(&dest) {
                        *a = Action::Go(dest)
                    }
                }
                p.editing = false;
                p.address = p.path.display().to_string();
            }
        } else {
            let mut crumbs = p
                .path
                .ancestors()
                .map(|p| (p.to_owned(), basename(p)))
                .collect::<Vec<_>>();
            let mut used = 48.;
            let mut keep = 0;
            for (_, s) in &crumbs {
                let len = (ui
                    .painter()
                    .layout_no_wrap(s.clone(), font(14.), t.soft)
                    .size()
                    .x
                    + 32.)
                    .min(220.);
                if keep > 0 && used + len > address.width() {
                    break;
                }
                keep += 1;
                used += len;
            }
            let mut x = offset;
            if keep < crumbs.len() {
                let mut overflow = child(ui, "ancestors", rect(x, y + 2., 33., 30.));
                overflow.menu_button(ic::DOTS_THREE, |u| {
                    for (p, name) in crumbs.iter().skip(keep).rev() {
                        if u.button(name).clicked() {
                            *a = Action::Go(p.clone());
                            u.close()
                        }
                    }
                });
                x += 33.;
            } else {
                if !crate::icons::paint(ui, rect(x + 2., y + 7., 19., 19.), "This PC") {
                    center(ui, rect(x, y, 22., 33.), ic::DESKTOP, 17., t.muted);
                }
                x += 26.
            }
            crumbs.truncate(keep);
            for (i, (path, name)) in crumbs.into_iter().rev().enumerate() {
                let last = path == p.path;
                if i > 0 {
                    center(ui, rect(x, y, 18., 33.), ic::CARET_RIGHT, 12., t.muted);
                    x += 18.
                }
                let f = if last { bold(13.5) } else { font(13.5) };
                let len = (ui
                    .painter()
                    .layout_no_wrap(name.clone(), f.clone(), t.text)
                    .size()
                    .x
                    + 14.)
                    .min(202.)
                    .min(address.right() - x - 15.)
                    .max(1.);
                let rr = rect(x, y + 2., len, 29.);
                let res = ui
                    .interact(rr, ui.id().with(("crumb", i)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if res.hovered() {
                    ui.painter().rect_filled(rr, 5., t.active);
                }
                text(
                    ui,
                    rr.shrink2(vec2(6., 0.)),
                    &name,
                    f,
                    if last { t.text } else { t.soft },
                );
                if res.middle_clicked() {
                    *a = Action::Tab(path.clone())
                }
                if res.clicked() {
                    if last {
                        p.editing = true;
                        p.focus_address = true
                    } else {
                        *a = Action::Go(path)
                    }
                }
                x += len;
            }
            if ui
                .interact(
                    rect(x, y, address.right() - x, 33.),
                    Id::new("edit path"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::Text)
                .clicked()
            {
                p.editing = true;
                p.focus_address = true
            }
        }
        center(
            ui,
            rect(search.left() + 8., y, 22., 33.),
            ic::MAGNIFYING_GLASS,
            18.,
            t.muted,
        );
        let mut inner = child(
            ui,
            "search",
            rect(search.left() + 36., y + 5., sw - 70., 25.),
        );
        let hint = if sw > 178. {
            format!("Search {}", basename(&p.path))
        } else {
            "Search".into()
        };
        let res = inner.add(
            TextEdit::singleline(&mut p.query)
                .font(font(14.))
                .frame(false)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        );
        if p.focus_search {
            focus_all(ui, &res, &p.query, None);
            p.focus_search = false
        }
        ui.painter().rect_stroke(
            search,
            5.,
            Stroke::new(1.0f32, if res.has_focus() { t.accent } else { t.line }),
            StrokeKind::Inside,
        );
        if res.changed() {
            p.search()
        }
        if res.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            p.clear_query()
        }
        if !p.query.is_empty()
            && tool(
                ui,
                t,
                rect(search.right() - 31., y + 2., 28., 28.),
                ic::X,
                "Clear search",
                false,
                true,
            )
        {
            p.clear_query()
        }
    }
    pub fn dialogs(&mut self, ctx: &Context) {
        let Some(mut d) = self.dialog.take() else {
            return;
        };
        let mut close = false;
        let mut command = Action::None;
        let mut confirm = false;
        let result=Modal::new(Id::new("dialog")).frame(Frame::window(&ctx.style()).inner_margin(22)).show(ctx,|ui|{
        ui.set_width(415.);
        ui.spacing_mut().item_spacing.y=10.;
        match &mut d{
            Dialog::Input{rename,dir,value,first,text}=>{
                ui.heading(if rename.is_some(){"Rename"}else if *text{"New text file"}else{"New folder"});
                ui.label(RichText::new(dir.display().to_string()).weak().small());
                let edit=ui.add(TextEdit::singleline(value).desired_width(f32::INFINITY));
                if *first{focus_all(ui,&edit,value,if rename.as_ref().is_some_and(|p|p.is_file())||*text{std::path::Path::new(value).file_stem().map(|s|s.to_string_lossy().chars().count())}else{None});*first=false}
                confirm=(edit.lost_focus()&&ui.input(|i|i.key_pressed(Key::Enter)))||primary(ui,"Save",false);
                if confirm{
                    let from=rename.clone();let folder=dir.clone();let name=value.clone();let txt=*text;
                    let new=from.as_deref().and_then(|p|p.parent()).unwrap_or(&folder).join(&name);
                    self.background(ctx,true,"",Some(new),move||match from{Some(path)=>super::shell::rename(&path,&name),None if txt=>super::shell::new_text(&folder,&name),_=>super::shell::new_folder(&folder,&name)});
                }
            }
            Dialog::Recycle(paths)=>{
                ui.heading("Move to the Recycle Bin?");
                summarize(ui,paths);ui.label("Windows may ask for confirmation if an item cannot be recycled.");
                if primary(ui,"Move to Recycle Bin",true){
                    let v=paths.clone();self.background(ctx,true,"",None,move||super::shell::recycle(&v));confirm=true;
                }
            }
            Dialog::Transfer(paths,dest)=>{
                ui.heading("Copy or move here?");summarize(ui,paths);ui.label(format!("Destination   {}",dest.display()));
                ui.horizontal(|ui|{
                    for (label,moving) in [("Copy",false),("Move",true)]{
                        if primary(ui,label,false){let v=paths.clone();let dest=dest.clone();self.background(ctx,true,"",None,move||super::shell::transfer(&v,&dest,moving));confirm=true}
                    }
                });
            }
            Dialog::Error(e)=>{ui.heading("File operation");ui.label(&*e);}
            Dialog::Help=>{
                ui.heading("Keyboard shortcuts");
                ScrollArea::vertical().max_height((ctx.content_rect().height()-175.).max(185.)).show(ui,|ui|{
                    Grid::new("help").num_columns(2).spacing([25.,8.]).show(ui,|ui|{
                        for (key,desc) in [
                        ("Space / Esc","Open or close a large preview"),("Arrows","Browse and preview files"),("Enter / Alt+Enter","Open / Properties"),("Ctrl+L / Ctrl+F","Enter a path / Search subfolders"),("Alt+Left / Right / Up","Back / Forward / Parent folder"),("Ctrl+T / W / Tab","New tab / Close / Next tab"),("Ctrl+N / Ctrl+Shift+N","New window / New folder"),("F9 / Tab","Split view / Switch panes"),("Ctrl+1 / Ctrl+2","Details / Grid"),("Alt+P / Ctrl+B","Preview pane / Sidebar"),("Ctrl+D / Ctrl+H","Pin folder / Hidden items"),("Ctrl+A / Shift+click","Select all / Select a range"),("Ctrl+C / X / V","Copy / Cut / Paste"),("Ctrl+Shift+C","Copy selected paths"),("F2 / Delete","Rename / Recycle"),("F5 / F11","Refresh / Full screen"),("Ctrl+drag","Copy to another app"),("Middle click","Open folder in new tab")]{ui.strong(key);ui.label(desc);ui.end_row()}
                    });
                    ui.separator();ui.label("Search by name or combine filters such as ext:pdf size:>1mb, *.stl or kind:image. Type directly in the file list to jump to a name.");
                });
            }
            Dialog::Settings=>{
                ui.heading("Settings");
                let mut changed=false;
                changed|=ui.checkbox(&mut self.prefs.sidebar,"Show sidebar").changed();
                changed|=ui.checkbox(&mut self.prefs.preview,"Show preview pane").changed();
                changed|=ui.checkbox(&mut self.prefs.compact,"Compact file rows").changed();
                if ui.button("Reset pane width").clicked(){self.prefs.width=0.;changed=true}
                if ui.checkbox(&mut self.prefs.manual_preview,"Only load previews when I press Space").changed(){changed=true;self.depot.cancel_pending()}
                ui.add_enabled_ui(!self.prefs.manual_preview,|ui|{
                    if ui.checkbox(&mut self.prefs.thumbnails,"Generate thumbnails for visible grid items").changed(){changed=true;self.depot.cancel_pending()}
                });
                let mut hidden=self.prefs.hidden;
                if ui.checkbox(&mut hidden,"Show hidden and system items").changed(){command=Action::Hidden}
                let mut dark=self.prefs.dark;if ui.checkbox(&mut dark,"Dark mode").changed(){command=Action::Theme}
                ui.separator();ui.strong("Start folder");
                ui.label(self.prefs.start.as_ref().map(|p|p.display().to_string()).unwrap_or_else(||"Home".into()));
                ui.horizontal(|ui|{
                    if ui.button("Use current folder").clicked(){self.prefs.start=Some(self.p().path.clone());changed=true}
                    if ui.button("Use home").clicked(){self.prefs.start=None;changed=true}
                });
                ui.separator();ui.strong("Explorer companion");
                ui.label("Press Ctrl+Alt+Space in Windows Explorer to preview a selected file. Use the tray icon to quit the companion.");
                if ui.button("Start companion").clicked(){command=Action::Companion;close=true}
                if changed{self.save()}
            }
        }
        if ui.button(if matches!(d,Dialog::Help|Dialog::Settings|Dialog::Error(_)){"Close"}else{"Cancel"}).clicked(){close=true}
    });
        if !confirm
            && !close
            && !result.should_close()
            && !ctx.input(|i| i.key_pressed(Key::Escape))
        {
            self.dialog = Some(d)
        }
        self.action(ctx, command);
    }
}
fn primary(ui: &mut Ui, s: &str, danger: bool) -> bool {
    ui.add(
        Button::new(RichText::new(s).color(Color32::WHITE))
            .fill(if danger { rgb(0xc73a44) } else { rgb(0x0067c0) })
            .min_size(vec2(92., 34.)),
    )
    .clicked()
}
fn summarize(ui: &mut Ui, v: &[PathBuf]) {
    for p in v.iter().take(4) {
        ui.label(p.display().to_string());
    }
    if v.len() > 4 {
        ui.label(format!("And {} more", v.len() - 4));
    }
}
#[allow(clippy::too_many_arguments)]
fn listing(
    ui: &mut Ui,
    t: Palette,
    p: &mut Pane,
    depot: &mut Depot,
    drag: &mut Option<Vec<PathBuf>>,
    prefs: &super::Settings,
    a: &mut Action,
    other: Option<&PathBuf>,
) -> Option<PathBuf> {
    let compact = prefs.compact;
    let mut r = ui.max_rect();
    let w = r.width();
    let x = r.left() + 16.;
    let date_w = if w >= 466. { 147. } else { 0. };
    let size_w = if w >= 311. { 78. } else { 0. };
    let type_w = if w >= 590. { 88. } else { 0. };
    let size_x = r.right() - size_w - 13.;
    let type_x = size_x - type_w;
    let date_x = type_x - date_w;
    let name_w = (date_x - x - 10.).max(90.);
    let recursive = !p.query.is_empty();
    let grid = p.grid;
    if !grid {
        let header = rect(r.left(), r.top(), r.width(), 33.);
        line(ui, header, t.bg);
        line(ui, rect(r.left(), header.bottom(), w, 1.), t.line);
        for (s, label, x, width) in [
            (Sort::Name, "Name", x, name_w),
            (Sort::Modified, "Date modified", date_x, date_w),
            (Sort::Type, "Type", type_x, type_w),
            (Sort::Size, "Size", size_x, size_w),
        ] {
            if width == 0. {
                continue;
            }
            let rr = rect(x, r.top(), width, 33.);
            if s != Sort::Name {
                line(ui, rect(x - 9., r.top() + 7., 1., 19.), t.line)
            }
            let res = ui
                .interact(rr, ui.id().with(label), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if res.hovered() {
                ui.painter().rect_filled(rr, 0., t.hover);
            }
            let txt = if s == p.sort {
                format!(
                    "{}  {}",
                    label,
                    if p.desc { ic::CARET_DOWN } else { ic::CARET_UP }
                )
            } else {
                label.to_owned()
            };
            text(
                ui,
                rr,
                &txt,
                bold(12.5),
                if s == p.sort { t.accent } else { t.muted },
            );
            if res.clicked() {
                p.sort_by(s)
            }
        }
        r.min.y += 35.;
    } else {
        r.min.y += 9.;
    }
    if p.items.is_empty() {
        if p.loading() {
            loading_ring(ui, r.center(), 10., t.accent);
        } else {
            let s = if let Some(e) = &p.error {
                format!("Cannot open this folder\n{e}")
            } else if recursive {
                "No matching items".into()
            } else {
                "This folder is empty".into()
            };
            center(
                ui,
                rect(r.left(), r.center().y - 60., w, 44.),
                if recursive {
                    ic::MAGNIFYING_GLASS
                } else {
                    ic::FOLDER_OPEN
                },
                36.,
                t.muted,
            );
            center(
                ui,
                rect(r.left(), r.center().y - 12., w, 66.),
                &s,
                14.,
                t.soft,
            );
        }
    }
    let cols = if grid {
        ((w - 16.) / 139.).floor().max(1.) as usize
    } else {
        1
    };
    p.columns = cols;
    let height = if grid {
        154.
    } else if recursive {
        53.
    } else if compact {
        24.
    } else {
        30.
    };
    let mut inner = child(ui, "scroll", r);
    let rows = p.items.len().div_ceil(cols);
    let mut area = ScrollArea::vertical()
        .id_salt(("contents", p.id, grid))
        .auto_shrink([false, false]);
    if p.reset_scroll {
        area = area.vertical_scroll_offset(0.);
        p.reset_scroll = false
    }
    if p.scroll {
        if let Some(i) = p.current {
            let ypos = (i / cols) as f32 * height;
            let id = inner.make_persistent_id(("contents", p.id, grid));
            let offset = egui::scroll_area::State::load(ui.ctx(), id).map_or(0., |st| st.offset.y);
            if ypos < offset || ypos + height > offset + r.height() {
                area = area.vertical_scroll_offset((ypos - r.height() * 0.4).max(0.))
            }
        }
        p.scroll = false;
    }

    inner.spacing_mut().item_spacing.y = 0.;
    let mut drop = None;
    let mut over = false;
    let result = area.show_rows(&mut inner, height, rows, |ui, range| {
        let cw = (ui.available_width() - 12.) / cols as f32;
        for row in range {
            let (rowrect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            for col in 0..cols {
                let idx = row * cols + col;
                if idx >= p.items.len() {
                    break;
                }
                let cell = rect(
                    rowrect.left() + 6. + cw * col as f32,
                    rowrect.top(),
                    cw,
                    height,
                )
                .shrink2(if grid { vec2(4., 4.) } else { vec2(0., 1.) });
                let res = ui.interact(
                    cell,
                    ui.id().with(("entry", p.id, idx)),
                    Sense::click_and_drag(),
                );
                let hovered = res.contains_pointer();
                over |= hovered;
                if res.clicked()
                    || res.double_clicked()
                    || res.secondary_clicked()
                    || res.drag_started()
                {
                    let m = ui.input(|i| i.modifiers);
                    if res.clicked() || !p.selected.contains(&idx) {
                        p.select(idx, m.ctrl && !res.drag_started(), m.shift)
                    } else {
                        p.current = Some(idx)
                    }
                    if res.double_clicked() {
                        *a = Action::Open
                    }
                    if res.drag_started() {
                        if m.ctrl {
                            *a = Action::Drag(p.paths())
                        } else {
                            *drag = Some(p.paths())
                        }
                    }
                }
                let e = &p.items[idx];
                let selected = p.selected.contains(&idx);
                let dropping = hovered
                    && e.folder
                    && (drag.is_some() || ui.input(|i| !i.raw.hovered_files.is_empty()));
                if hovered && e.folder {
                    drop = Some(e.path.clone())
                }
                if selected || hovered || dropping {
                    ui.painter().rect_filled(
                        cell,
                        4.,
                        if selected || dropping {
                            t.active
                        } else {
                            t.hover
                        },
                    );
                }
                if dropping {
                    ui.painter().rect_stroke(
                        cell,
                        7.,
                        Stroke::new(1.5f32, t.accent),
                        StrokeKind::Inside,
                    );
                }
                let c = if e.hidden() { t.muted } else { t.text };
                if grid {
                    let ir = cell.shrink(8.);
                    let pic = rect(ir.left(), ir.top(), ir.width(), ir.height() - 31.);
                    let img = if !e.folder
                        && (matches!(e.kind(), "Model" | "Image" | "Video" | "Audio")
                            || e.ext == "pdf")
                        && !e.offline()
                    {
                        if prefs.thumbnails && !prefs.manual_preview {
                            depot.get(&Asset::new(e, 0, true, false))
                        } else {
                            depot.cached(&Asset::new(e, 0, false, prefs.hidden))
                        }
                    } else {
                        None
                    };
                    if let Some(Content::Picture(h, _)) = img {
                        paint_image(ui, h.id(), fitted(h.size_vec2(), pic.shrink(3.)))
                    } else {
                        file_icon(
                            ui,
                            Rect::from_center_size(pic.center(), vec2(62., 62.)),
                            e,
                            t,
                        )
                    }
                    let max = ir.width();
                    let width = ui
                        .painter()
                        .layout_no_wrap(e.name.clone(), font(13.5), c)
                        .size()
                        .x
                        .min(max);
                    text(
                        ui,
                        rect(
                            ir.center().x - width / 2.,
                            ir.bottom() - 26.,
                            width + 1.,
                            25.,
                        ),
                        &e.name,
                        font(13.5),
                        c,
                    );
                } else {
                    if selected && p.current == Some(idx) {
                        ui.painter().rect_filled(
                            rect(cell.left(), cell.top() + 6., 3., cell.height() - 12.),
                            2.,
                            t.accent,
                        );
                    }
                    let cy = cell.center().y;
                    let s = if compact { 16. } else { 18. };
                    file_icon(
                        ui,
                        Rect::from_center_size(pos2(x + 11., cy), vec2(s, s)),
                        e,
                        t,
                    );
                    text(
                        ui,
                        rect(
                            x + 28.,
                            cy - if recursive { 22. } else { 13. },
                            name_w - 28.,
                            26.,
                        ),
                        &e.name,
                        font(13.5),
                        c,
                    );
                    if recursive {
                        if let Some(parent) = e.path.parent() {
                            text(
                                ui,
                                rect(x + 28., cy + 2., name_w - 28., 20.),
                                &parent.display().to_string(),
                                font(11.5),
                                t.muted,
                            )
                        }
                    }
                    let col = |x, width: f32, s: &str| {
                        if width > 0. {
                            text(
                                ui,
                                rect(x, cy - 13., width - 6., 26.),
                                s,
                                font(13.),
                                t.muted,
                            )
                        }
                    };
                    col(date_x, date_w, &date(e.modified));
                    let upper = if e.ext.is_empty() {
                        String::new()
                    } else {
                        format!("{} file", e.ext.to_uppercase())
                    };
                    col(
                        type_x,
                        type_w,
                        if e.ext.is_empty() { e.kind() } else { &upper },
                    );
                    if !e.folder {
                        col(size_x, size_w, &size(e.len))
                    }
                }
                if res.middle_clicked() && e.folder {
                    *a = Action::Tab(e.path.clone())
                }
                res.widget_info(|| {
                    WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, &e.name)
                });
                res.context_menu(|u| {
                    u.set_min_width(195.);
                    u.spacing_mut().item_spacing.y = 3.;
                    let mut item = |name: &str, act: Action| {
                        if u.button(name).clicked() {
                            *a = act;
                            u.close()
                        }
                    };
                    if p.selected.len() == 1 {
                        item("Open", Action::Open);
                        if e.folder {
                            item("Open in new tab", Action::Tab(e.path.clone()));
                            item("Pin or unpin", Action::Pin(e.path.clone()))
                        } else {
                            item("Open with…", Action::OpenWith)
                        }
                        item("Quick preview", Action::Quick);
                        item("Rename", Action::Rename);
                    }
                    item("Cut", Action::Copy(true));
                    item("Copy", Action::Copy(false));
                    item("Copy path", Action::CopyPath);
                    if let Some(d) = other {
                        item(
                            "Copy or move to other pane…",
                            Action::Transfer(p.paths(), d.clone()),
                        )
                    }
                    item("Move to Recycle Bin…", Action::Delete);
                    if p.selected.len() == 1 {
                        item("Show in Explorer", Action::Reveal);
                        item("Properties", Action::Properties);
                        item("Windows menu…", Action::Menu)
                    }
                });
                res.on_hover_text(e.path.display().to_string());
            }
        }
    });
    let blanks = rect(
        r.left(),
        r.top() + result.content_size.y - result.state.offset.y,
        r.width(),
        r.height() - result.content_size.y + result.state.offset.y,
    );
    if blanks.height() > 1. {
        let b = ui.interact(blanks.intersect(r), ui.id().with("blanks"), Sense::click());
        if b.clicked() && !over {
            p.clear_selection()
        }
        b.context_menu(|u| {
            for (name, action) in [
                ("New folder", Action::NewFolder),
                ("New text file", Action::NewText),
                ("Paste", Action::Paste),
                ("Open terminal", Action::Terminal),
                ("Pin this folder", Action::Pin(p.path.clone())),
            ] {
                if u.button(name).clicked() {
                    *a = action;
                    u.close()
                }
            }
        });
    }
    drop
}
