use crate::{
    catalog::{basename, Sort},
    chrome, icons,
    style::*,
    Action, App,
};
use egui::*;
use egui_phosphor::regular as ic;
pub const TITLE: f32 = 40.;
pub const ADDRESS: f32 = 49.;
const CAPTION_WIDTH: f32 = 46.;

fn glyph(ui: &Ui, r: Rect, c: char, color: Color32) {
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        c.to_string(),
        FontId::new(10., FontFamily::Name("Fluent".into())),
        color,
    );
}
impl App {
    pub fn caption(&self, ui: &Ui, t: Palette, drag: Rect) {
        let ctx = ui.ctx();
        if !self.custom_frame || ctx.input(|i| i.viewport().fullscreen == Some(true)) {
            chrome::layout(ctx, Rect::NOTHING, Rect::NOTHING);
            return;
        }
        let w = ui.max_rect().right();
        let max = rect(w - 2. * CAPTION_WIDTH, 0., CAPTION_WIDTH, TITLE - 2.);
        let blocked = self.dialog.is_some() || Popup::is_any_open(ctx);
        let hot = if blocked {
            chrome::layout(ctx, Rect::NOTHING, Rect::NOTHING);
            false
        } else {
            chrome::layout(ctx, drag, max)
        };
        let zoomed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let hover = if self.prefs.dark {
            rgb(0x393939)
        } else {
            rgb(0xe0e4e8)
        };
        for (i, (name, code)) in [
            ("Minimise", '\u{e921}'),
            (
                if zoomed { "Restore" } else { "Maximise" },
                if zoomed { '\u{e923}' } else { '\u{e922}' },
            ),
            ("Close", '\u{e8bb}'),
        ]
        .into_iter()
        .enumerate()
        {
            let rr = max.translate(vec2((i as f32 - 1.) * CAPTION_WIDTH, 0.));
            let res = ui.interact(rr, Id::new(("caption", i)), Sense::click());
            res.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
            let over = !blocked && (if i == 1 { hot } else { res.hovered() });
            if over {
                line(ui, rr, if i == 2 { rgb(0xc42b1c) } else { hover });
            }
            glyph(
                ui,
                rr,
                code,
                if over && i == 2 {
                    Color32::WHITE
                } else {
                    t.text
                },
            );
            if res.clicked() && !blocked {
                ctx.send_viewport_cmd(match i {
                    0 => ViewportCommand::Minimized(true),
                    1 => ViewportCommand::Maximized(!zoomed),
                    _ => ViewportCommand::Close,
                });
            }
        }
    }
    pub fn title_row(&mut self, ui: &mut Ui, t: Palette, a: &mut Action) {
        let w = ui.max_rect().right();
        line(ui, rect(0., 0., w, TITLE), t.rail);
        let logo = rect(8., 9., 23., 23.);
        paint_image(ui, self.logo.id(), logo);
        let res = ui.interact(logo, Id::new("lumen"), Sense::click());
        if res.clicked() || res.secondary_clicked() {
            chrome::system_menu()
        }
        res.on_hover_text("Lumen");
        let start = 39.;
        let available = w - start - 3. * CAPTION_WIDTH - 106.;
        let count = self.tabs.len();
        let tw = ((available - 38.) / count as f32).clamp(124., 224.);
        let show = ((available - 38.) / tw).floor().max(1.) as usize;
        let first = (self.active + 1).saturating_sub(show);
        let end = (first + show).min(count);
        let mut x = start;
        for (i, p) in self.tabs.iter().enumerate().take(end).skip(first) {
            let rr = rect(x, 6., tw - 1., TITLE - 6.);
            let close = rect(rr.right() - 28., rr.top() + 6., 22., 22.);
            let response = ui.interact(
                Rect::from_min_max(rr.min, pos2(close.left(), rr.bottom())),
                Id::new(("title tab", p.id)),
                Sense::click(),
            );
            response.widget_info(|| {
                WidgetInfo::selected(
                    WidgetType::SelectableLabel,
                    true,
                    i == self.active,
                    basename(&p.path),
                )
            });
            let active = self.active == i;
            if active || response.hovered() || self.right == Some(i) || self.left == i {
                let rounding = CornerRadius {
                    nw: 8,
                    ne: 8,
                    sw: 0,
                    se: 0,
                };
                ui.painter()
                    .rect_filled(rr, rounding, if active { t.bg } else { t.hover });
            } else {
                line(ui, rect(rr.right() - 1., rr.top() + 8., 1., 19.), t.line)
            }
            let icon = rect(x + 12., rr.top() + 8., 18., 18.);
            let place = self
                .places
                .iter()
                .find(|(_, path)| path == &p.path)
                .map(|(s, _)| *s);
            if !icons::paint(ui, icon, place.unwrap_or("dir")) {
                folder(ui, icon)
            }
            let s = place
                .map(str::to_owned)
                .unwrap_or_else(|| basename(&p.path));
            text(
                ui,
                rect(x + 39., rr.top(), tw - 76., rr.height()),
                &s,
                font(13.5),
                if active { t.text } else { t.soft },
            );
            let close_res = ui.interact(close, Id::new(("close tab", p.id)), Sense::click());
            if close_res.hovered() {
                ui.painter().rect_filled(close, 4., t.line);
            }
            center(ui, close, ic::X, 13., t.soft);
            close_res.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Close tab"));
            if close_res.on_hover_text("Close tab   Ctrl+W").clicked() || response.middle_clicked()
            {
                *a = Action::Close(i)
            } else if response.clicked() {
                *a = Action::Switch(i)
            }
            response.context_menu(|u| {
                if u.button("Duplicate tab").clicked() {
                    *a = Action::Tab(p.path.clone());
                    u.close()
                }
                if u.button("Close tab").clicked() {
                    *a = Action::Close(i);
                    u.close()
                }
            });
            response.on_hover_text(p.path.display().to_string());
            x += tw;
        }
        if tool(
            ui,
            t,
            rect(x + 4., 7., 31., 30.),
            ic::PLUS,
            "New tab   Ctrl+T",
            false,
            true,
        ) {
            *a = Action::Tab(self.p().path.clone())
        }
        x += 41.;
        if count > show {
            let mut sub = child(ui, "tab list", rect(x, 7., 35., 32.));
            sub.menu_button(ic::CARET_DOWN, |u| {
                ScrollArea::vertical().max_height(380.).show(u, |u| {
                    for (i, p) in self.tabs.iter().enumerate() {
                        if u.selectable_label(i == self.active, p.path.display().to_string())
                            .clicked()
                        {
                            *a = Action::Switch(i);
                            u.close()
                        }
                    }
                });
            });
            x += 38.;
        }
        let settings = w - 3. * CAPTION_WIDTH - 41.;
        if tool(
            ui,
            t,
            rect(settings, 5., 32., 30.),
            ic::GEAR_SIX,
            "Settings",
            false,
            true,
        ) {
            *a = Action::Settings
        }
        self.caption(ui, t, rect(x, 0., settings - x - 4., TITLE));
    }

    // Keep the file commands beside the path. Narrow windows move less common commands into More.
    pub fn commands(&mut self, ui: &mut Ui, t: Palette, a: &mut Action) -> f32 {
        let w = ui.max_rect().width();
        let y = TITLE + 9.;
        let n = self.p().selected.len();
        let mut x = w - 41.;
        let mut more = child(ui, "more", rect(x, y + 1., 37., 31.));
        more.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        more.menu_button(RichText::new(ic::DOTS_THREE).size(18.), |u| {
            u.set_min_width(197.);
            let mut choice = |s: &str, action: Action, enabled: bool| {
                if u.add_enabled(enabled, Button::new(s)).clicked() {
                    *a = action;
                    u.close()
                }
            };
            choice("New folder", Action::NewFolder, true);
            choice("New text file", Action::NewText, true);
            choice("New window", Action::Window, true);
            if w < 1150. {
                choice("Cut", Action::Copy(true), n > 0);
                choice("Copy", Action::Copy(false), n > 0);
                choice("Paste", Action::Paste, true);
                choice("Rename", Action::Rename, n == 1);
                choice("Recycle", Action::Delete, n > 0);
            }
            choice("Copy path", Action::CopyPath, true);
            choice("Open in Terminal", Action::Terminal, true);
            choice(
                if self.prefs.pins.contains(&self.p().path) {
                    "Unpin from Quick access"
                } else {
                    "Pin to Quick access"
                },
                Action::Pin(self.p().path.clone()),
                true,
            );
            choice(
                if self.prefs.hidden {
                    "Hide hidden items"
                } else {
                    "Show hidden items"
                },
                Action::Hidden,
                true,
            );
            choice(
                if self.prefs.dark {
                    "Light mode"
                } else {
                    "Dark mode"
                },
                Action::Theme,
                true,
            );
            choice("Keyboard shortcuts", Action::Help, true);
            u.separator();
            if u.checkbox(&mut self.prefs.sidebar, "Navigation pane")
                .changed()
            {
                self.save()
            }
            if u.checkbox(&mut self.prefs.compact, "Compact view")
                .changed()
            {
                self.save()
            }
        });
        x -= 35.;
        if tool(
            ui,
            t,
            rect(x, y, 31., 31.),
            ic::SIDEBAR_SIMPLE,
            "Preview pane   Alt+P",
            self.prefs.preview,
            true,
        ) {
            *a = Action::TogglePreview
        }
        x -= 35.;
        if tool(
            ui,
            t,
            rect(x, y, 31., 31.),
            ic::COLUMNS,
            "Split panes   F9",
            self.right.is_some(),
            true,
        ) {
            *a = Action::Split
        }
        if w > 820. {
            x -= 39.;
            let mut sort = child(ui, "sort", rect(x, y + 1., 38., 32.));
            sort.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            sort.menu_button(
                RichText::new(if self.p().desc {
                    ic::SORT_DESCENDING
                } else {
                    ic::SORT_ASCENDING
                })
                .size(18.),
                |u| {
                    u.set_min_width(154.);
                    for s in [Sort::Name, Sort::Modified, Sort::Type, Sort::Size] {
                        if u.selectable_label(self.p().sort == s, format!("{s:?}"))
                            .clicked()
                        {
                            self.pm().sort_by(s);
                            u.close()
                        }
                    }
                    u.separator();
                    for (s, desc) in [("Ascending", false), ("Descending", true)] {
                        if u.selectable_label(self.p().desc == desc, s).clicked() {
                            if self.p().desc != desc {
                                let so = self.p().sort;
                                self.pm().sort_by(so)
                            }
                            u.close()
                        }
                    }
                },
            )
            .response
            .on_hover_text("Sort by");
        }
        if w > 930. {
            x -= 9.;
            line(ui, rect(x, y + 5., 1., 21.), t.line);
            x -= 5.;
            if w >= 1150. {
                for (ic, tip, enabled, what) in [
                    (
                        ic::TRASH,
                        "Move to Recycle Bin   Delete",
                        n > 0,
                        Action::Delete,
                    ),
                    (
                        ic::PENCIL_SIMPLE_LINE,
                        "Rename   F2",
                        n == 1,
                        Action::Rename,
                    ),
                    (ic::CLIPBOARD_TEXT, "Paste   Ctrl+V", true, Action::Paste),
                    (ic::COPY, "Copy   Ctrl+C", n > 0, Action::Copy(false)),
                    (ic::SCISSORS, "Cut   Ctrl+X", n > 0, Action::Copy(true)),
                ] {
                    x -= 35.;
                    if tool(ui, t, rect(x, y, 31., 31.), ic, tip, false, enabled) {
                        *a = what
                    }
                }
            }
            x -= 35.;
            if tool(
                ui,
                t,
                rect(x, y, 31., 31.),
                ic::FOLDER_PLUS,
                "New folder   Ctrl+Shift+N",
                false,
                true,
            ) {
                *a = Action::NewFolder
            }
        }
        x - 6.
    }
}
