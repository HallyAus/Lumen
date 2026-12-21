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
        let side = if self.prefs.sidebar && w >= 900. {
            200.
        } else {
            0.
        };
        let top = 52.;
        let nav = 55.;
        let status = 31.;
        let bar = 49.;
        let min_files = if split { 572. } else { 347. };
        let preview = if self.prefs.preview && (w - side - min_files) > 258. {
            self.prefs.width.min(w - side - min_files).max(258.)
        } else {
            0.
        };
        let right = w - preview;
        line(ui, rect(0., 0., w, top), t.rail);
        paint_image(ui, self.logo.id(), rect(17., 10., 32., 32.));
        text(ui, rect(57., 0., 92., top), "Lumen", bold(21.), t.text);
        if tool(
            ui,
            t,
            rect(150., 10., 32., 32.),
            ic::SIDEBAR,
            "Sidebar   Ctrl+B",
            false,
            true,
        ) {
            self.prefs.sidebar = !self.prefs.sidebar;
            self.save()
        }
        let space = w - 323.;
        let tabw = ((space - 42.) / self.tabs.len() as f32).clamp(126., 206.);
        let mut strip = child(ui, "tabs", rect(199., 4., space, top - 4.));
        ScrollArea::horizontal()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut strip, |ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                ui.horizontal(|ui| {
                    for (i, p) in self.tabs.iter().enumerate() {
                        let (r, res) = ui.allocate_exact_size(vec2(tabw, 48.), Sense::click());
                        let is = i == self.active;
                        let close = rect(r.right() - 30., r.top() + 12., 22., 23.);
                        if is || res.hovered() || self.right == Some(i) || self.left == i {
                            let fill = if is { t.bg } else { t.line };
                            ui.painter().rect_filled(r.shrink2(vec2(0., 3.)), 8., fill);
                            if is {
                                line(ui, rect(r.left(), r.bottom() - 13., r.width(), 13.), fill)
                            }
                        }
                        if is {
                            ui.painter().rect_filled(
                                rect(r.left() + 10., r.top() + 4., r.width() - 20., 2.),
                                1.,
                                t.accent,
                            );
                        }
                        folder(ui, rect(r.left() + 13., r.top() + 15., 18., 18.));
                        text(
                            ui,
                            rect(r.left() + 39., r.top(), r.width() - 70., r.height()),
                            &basename(&p.path),
                            if is { bold(14.) } else { font(14.) },
                            if is { t.text } else { t.soft },
                        );
                        if tool(ui, t, close, ic::X, "Close tab   Ctrl+W", false, true)
                            || res.middle_clicked()
                        {
                            *a = Action::Close(i)
                        } else if res.clicked() {
                            *a = Action::Switch(i)
                        }
                        res.on_hover_text(p.path.display().to_string());
                    }
                    let (r, _) = ui.allocate_exact_size(vec2(37., 44.), Sense::hover());
                    if tool(
                        ui,
                        t,
                        r.shrink2(vec2(2., 6.)),
                        ic::PLUS,
                        "New tab   Ctrl+T",
                        false,
                        true,
                    ) {
                        *a = Action::Tab(self.p().path.clone())
                    }
                });
            });
        if tool(
            ui,
            t,
            rect(w - 118., 10., 33., 33.),
            if self.prefs.dark { ic::SUN } else { ic::MOON },
            "Change theme",
            false,
            true,
        ) {
            *a = Action::Theme
        }
        if tool(
            ui,
            t,
            rect(w - 80., 10., 33., 33.),
            ic::QUESTION,
            "Keyboard shortcuts   F1",
            false,
            true,
        ) {
            *a = Action::Help
        }
        if tool(
            ui,
            t,
            rect(w - 42., 10., 33., 33.),
            ic::GEAR_SIX,
            "Settings",
            false,
            true,
        ) {
            *a = Action::Settings
        }
        self.navigation(ui, t, rect(0., top, w, nav), a);
        let y = top + nav;
        let bottom = h - status;
        line(ui, rect(0., y - 1., w, 1.), t.line);
        if side > 0. {
            self.sidebar(ui, t, rect(0., y, side, bottom - y), a);
            line(ui, rect(side - 1., y, 1., bottom - y), t.line)
        }
        self.toolbar(ui, t, rect(side, y, w - side, bar), a);
        let start = y + bar;
        line(ui, rect(side, start - 1., w - side, 1.), t.line);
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
            rect(18., bottom, w - 335., status),
            &s,
            font(12.5),
            t.soft,
        );
        text(
            ui,
            rect(w - 291., bottom, 284., status),
            "Space   Quick preview       ·       F1   All shortcuts",
            font(12.5),
            t.muted,
        );
    }
    fn navigation(&mut self, ui: &mut Ui, t: Palette, r: Rect, a: &mut Action) {
        let y = r.top() + 11.;
        let w = r.width();
        let sw = (w * 0.246).clamp(210., 380.);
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
                rect(12. + i as f32 * 37., y, 33., 33.),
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
        let address = rect(166., y - 1., w - sw - 194., 35.);
        let search = rect(w - sw - 15., y - 1., sw, 35.);
        ui.painter().rect_filled(address, 8., t.stage);
        ui.painter().rect_filled(search, 8., t.stage);
        ui.painter().rect_stroke(
            address,
            8.,
            Stroke::new(1.0f32, if p.editing { t.accent } else { t.line }),
            StrokeKind::Inside,
        );
        let offset = address.left() + 10.;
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
            let mut used = 52.;
            let mut keep = 0;
            for (_, s) in &crumbs {
                let len = (ui
                    .painter()
                    .layout_no_wrap(s.clone(), font(14.), t.soft)
                    .size()
                    .x
                    + 37.)
                    .min(218.);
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
                center(ui, rect(x, y, 22., 33.), ic::HARD_DRIVE, 17., t.muted);
                x += 26.
            }
            crumbs.truncate(keep);
            for (i, (path, name)) in crumbs.into_iter().rev().enumerate() {
                let last = path == p.path;
                if i > 0 {
                    center(ui, rect(x, y, 18., 33.), ic::CARET_RIGHT, 12., t.muted);
                    x += 18.
                }
                let f = if last { bold(14.) } else { font(14.) };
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
        let res = inner.add(
            TextEdit::singleline(&mut p.query)
                .font(font(14.))
                .frame(false)
                .hint_text("Search this folder and subfolders")
                .desired_width(f32::INFINITY),
        );
        if p.focus_search {
            focus_all(ui, &res, &p.query, None);
            p.focus_search = false
        }
        ui.painter().rect_stroke(
            search,
            8.,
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
    fn toolbar(&mut self, ui: &mut Ui, t: Palette, r: Rect, a: &mut Action) {
        let y = r.top() + 8.;
        let n = self.p().selected.len();
        let mut x = r.left() + 12.;
        let w = r.width();
        let rr = rect(x, y, if w > 886. { 116. } else { 37. }, 32.);
        let res = ui
            .interact(rr, Id::new("create folder"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        ui.painter().rect_filled(
            rr,
            7.,
            if res.hovered() {
                rgb(0x3442bf)
            } else {
                rgb(0x4958d5)
            },
        );
        center(
            ui,
            rect(x + 6., y, 25., 32.),
            ic::FOLDER_PLUS,
            18.,
            Color32::WHITE,
        );
        if w > 886. {
            text(
                ui,
                rect(x + 35., y, 81., 32.),
                "New folder",
                bold(13.5),
                Color32::WHITE,
            )
        }
        if res.on_hover_text("New folder   Ctrl+Shift+N").clicked() {
            *a = Action::NewFolder
        }
        x = rr.right() + 10.;
        for (icon, tip, ok, action) in [
            (ic::SCISSORS, "Cut   Ctrl+X", n > 0, Action::Copy(true)),
            (ic::COPY, "Copy   Ctrl+C", n > 0, Action::Copy(false)),
            (ic::CLIPBOARD_TEXT, "Paste   Ctrl+V", true, Action::Paste),
            (ic::PENCIL_SIMPLE, "Rename   F2", n == 1, Action::Rename),
            (
                ic::TRASH,
                "Move to Recycle Bin   Delete",
                n > 0,
                Action::Delete,
            ),
            (ic::TERMINAL_WINDOW, "Open terminal", true, Action::Terminal),
            (
                ic::PUSH_PIN,
                "Pin or unpin this folder   Ctrl+D",
                true,
                Action::Pin(self.p().path.clone()),
            ),
        ] {
            if x > r.right() - 307. {
                break;
            }
            let on = icon == ic::PUSH_PIN && self.prefs.pins.contains(&self.p().path);
            if tool(ui, t, rect(x, y, 33., 32.), icon, tip, on, ok) {
                *a = action
            }
            x += 36.;
        }
        let mut sub = child(ui, "more", rect(x, y + 1., 48., 32.));
        sub.menu_button(RichText::new(ic::DOTS_THREE).size(18.), |ui| {
            ui.set_min_width(200.);
            for (name, ac) in [
                ("New text file", Action::NewText),
                ("New window", Action::Window),
                ("Copy path", Action::CopyPath),
                ("Open terminal", Action::Terminal),
                (
                    "Pin or unpin this folder",
                    Action::Pin(self.p().path.clone()),
                ),
                ("Show or hide hidden files", Action::Hidden),
                ("Settings", Action::Settings),
            ] {
                if ui.button(name).clicked() {
                    *a = ac;
                    ui.close()
                }
            }
        });
        let mut right = r.right() - 45.;
        for (i, (icon, tip, active)) in [
            (
                ic::SIDEBAR_SIMPLE,
                "Preview pane   Alt+P",
                self.prefs.preview,
            ),
            (ic::COLUMNS, "Split panes   F9", self.right.is_some()),
            (ic::SQUARES_FOUR, "Grid   Ctrl+2", self.p().grid),
            (ic::ROWS, "Details   Ctrl+1", !self.p().grid),
        ]
        .into_iter()
        .enumerate()
        {
            if tool(ui, t, rect(right, y, 34., 32.), icon, tip, active, true) {
                match i {
                    0 => *a = Action::TogglePreview,
                    1 => *a = Action::Split,
                    _ => {
                        self.pm().grid = i == 2;
                        self.pm().scroll = true;
                        self.prefs.grid = i == 2;
                        self.save()
                    }
                }
            }
            right -= 38.;
            if i == 1 {
                line(ui, rect(right + 30., y + 6., 1., 21.), t.line);
                right -= 13.
            }
        }
        let p = self.pm();
        if p.loading() && !p.query.is_empty() {
            if tool(
                ui,
                t,
                rect(right - 26., y, 33., 32.),
                ic::PAUSE,
                "Stop search",
                false,
                true,
            ) {
                p.stop()
            }
        } else {
            let mut sub = child(ui, "sort", rect(right - 53., y + 1., 85., 32.));
            sub.menu_button(
                format!(
                    "{}  Sort",
                    if p.desc {
                        ic::SORT_DESCENDING
                    } else {
                        ic::SORT_ASCENDING
                    }
                ),
                |ui| {
                    for s in [Sort::Name, Sort::Modified, Sort::Type, Sort::Size] {
                        if ui.selectable_label(s == p.sort, format!("{s:?}")).clicked() {
                            p.sort_by(s);
                            ui.close()
                        }
                    }
                },
            );
        }
    }
    fn sidebar(&mut self, ui: &mut Ui, t: Palette, r: Rect, a: &mut Action) {
        line(ui, r, t.rail);
        let mut inner = child(ui, "sidebar", r.shrink2(vec2(10., 6.)));
        ScrollArea::vertical().show(&mut inner, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            let label = |ui: &mut Ui, s: &str| {
                ui.add_space(7.);
                let (r, _) = ui.allocate_exact_size(vec2(162., 26.), Sense::hover());
                text(ui, r.translate(vec2(9., 0.)), s, bold(11.5), t.muted);
            };
            let mut pin_this = false;
            let mut row = |ui: &mut Ui,
                           path: &PathBuf,
                           title: &str,
                           icon: &str,
                           pin: bool,
                           free: Option<(u64, u64)>| {
                let (r, res) = ui.allocate_exact_size(
                    vec2(ui.available_width(), if free.is_some() { 60. } else { 34. }),
                    Sense::click(),
                );
                let active = *path == self.p().path;
                if active || res.hovered() {
                    ui.painter()
                        .rect_filled(r, 7., if active { t.active } else { t.line });
                }
                let c = if active { t.accent } else { t.soft };
                center(ui, rect(r.left() + 7., r.top(), 26., 34.), icon, 18., c);
                text(
                    ui,
                    rect(r.left() + 40., r.top(), r.width() - 42., 34.),
                    title,
                    if active { bold(14.) } else { font(14.) },
                    c,
                );
                if let Some((avail, all)) = free {
                    let bar = rect(r.left() + 40., r.top() + 32., r.width() - 50., 4.);
                    ui.painter().rect_filled(bar, 2., t.line);
                    ui.painter().rect_filled(
                        rect(
                            bar.left(),
                            bar.top(),
                            bar.width() * (1. - avail as f32 / all as f32),
                            4.,
                        ),
                        2.,
                        if avail < all / 10 {
                            rgb(0xd45057)
                        } else {
                            rgb(0x6372dd)
                        },
                    );
                    text(
                        ui,
                        rect(bar.left(), bar.bottom() + 3., bar.width(), 17.),
                        &format!("{} free", size(avail)),
                        font(11.5),
                        t.muted,
                    )
                }
                if res.clicked() {
                    *a = Action::Go(path.clone())
                }
                if res.middle_clicked() {
                    *a = Action::Tab(path.clone())
                }
                if let Some(v) = &self.drag {
                    if res.contains_pointer() && ui.input(|i| i.pointer.any_released()) {
                        *a = Action::Transfer(v.clone(), path.clone())
                    }
                }
                res.context_menu(|ui| {
                    if ui.button("Open in new tab").clicked() {
                        *a = Action::Tab(path.clone());
                        ui.close()
                    }
                    if ui
                        .button(if pin { "Unpin" } else { "Pin folder" })
                        .clicked()
                    {
                        *a = Action::Pin(path.clone());
                        ui.close()
                    }
                });
                res.on_hover_text(path.display().to_string());
            };
            label(ui, "PLACES");
            for (name, path) in &self.places {
                row(
                    ui,
                    path,
                    name,
                    match *name {
                        "Home" => ic::HOUSE,
                        "Desktop" => ic::DESKTOP,
                        "Documents" => ic::FILE_TEXT,
                        "Downloads" => ic::DOWNLOAD_SIMPLE,
                        "Pictures" => ic::IMAGE,
                        "Music" => ic::MUSIC_NOTES,
                        _ => ic::FILM_STRIP,
                    },
                    false,
                    None,
                )
            }
            label(ui, "PINNED");
            if self.prefs.pins.is_empty() {
                let (rr, res) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
                if res.hovered() {
                    ui.painter().rect_filled(rr, 6., t.line);
                }
                center(
                    ui,
                    rect(rr.left() + 7., rr.top(), 26., 34.),
                    ic::PLUS,
                    17.,
                    t.muted,
                );
                text(
                    ui,
                    rr.translate(vec2(40., 0.)),
                    "Pin this folder",
                    font(13.5),
                    t.muted,
                );
                if res.clicked() {
                    pin_this = true
                }
            }
            for path in &self.prefs.pins {
                row(ui, path, &basename(path), ic::PUSH_PIN, true, None)
            }
            label(ui, "DRIVES");
            for (path, free) in &self.drives {
                let drive = path.display().to_string();
                row(
                    ui,
                    path,
                    &format!("Drive {}", drive.trim_end_matches('\\')),
                    ic::HARD_DRIVE,
                    false,
                    *free,
                )
            }
            if pin_this {
                *a = Action::Pin(self.p().path.clone());
            }
        });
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
            .fill(if danger { rgb(0xc73a44) } else { rgb(0x4958d5) })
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
    let date_w = if w >= 505. { 155. } else { 0. };
    let size_w = if w >= 325. { 84. } else { 0. };
    let type_w = if w >= 645. { 86. } else { 0. };
    let size_x = r.right() - size_w - 13.;
    let type_x = size_x - type_w;
    let date_x = type_x - date_w;
    let name_w = (date_x - x - 10.).max(90.);
    let recursive = !p.query.is_empty();
    let grid = p.grid;
    if !grid {
        let header = rect(r.left(), r.top(), r.width(), 33.);
        line(ui, header, t.stage);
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
            ui.put(
                Rect::from_center_size(r.center(), vec2(24., 24.)),
                Spinner::new(),
            );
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
        29.
    } else {
        39.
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
                        7.,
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
                let c = if selected {
                    t.accent
                } else if e.hidden() {
                    t.muted
                } else {
                    t.text
                };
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
                    let s = if compact { 17. } else { 21. };
                    file_icon(
                        ui,
                        Rect::from_center_size(pos2(x + 11., cy), vec2(s, s)),
                        e,
                        t,
                    );
                    text(
                        ui,
                        rect(
                            x + 33.,
                            cy - if recursive { 22. } else { 13. },
                            name_w - 33.,
                            26.,
                        ),
                        &e.name,
                        if selected { bold(14.) } else { font(14.) },
                        c,
                    );
                    if recursive {
                        if let Some(parent) = e.path.parent() {
                            text(
                                ui,
                                rect(x + 33., cy + 2., name_w - 33., 20.),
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
                    let upper = e.ext.to_uppercase();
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
