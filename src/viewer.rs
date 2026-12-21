use super::{
    catalog::{date, size},
    depot::{Content, Key},
    mesh,
    style::*,
    Action, App,
};
use egui::*;
use egui_phosphor::regular as ic;
#[derive(Default)]
pub struct Viewer {
    key: Option<Key>,
    page: usize,
    zoom: f32,
    offset: Vec2,
    model: mesh::View,
}
impl App {
    pub fn viewer(&mut self, ui: &mut Ui, t: Palette, r: Rect, large: bool, a: &mut Action) {
        let p = &self.tabs[self.active];
        let w = r.width();
        let x = r.left();
        let y = r.top();
        let Some(e) = p.entry() else {
            if large {
                self.caption(ui, t, rect(x, y, w - 138., 40.));
                center(ui, r, "Opening…", 15., t.soft);
                return;
            }
            let rr = rect(x + 15., y, w - 30., 34.);
            text(ui, rr, "Preview", bold(13.5), t.text);
            if tool(
                ui,
                t,
                rect(r.right() - 39., y + 3., 28., 28.),
                ic::X,
                "Hide preview   Alt+P",
                false,
                true,
            ) {
                *a = Action::TogglePreview
            }
            let m = r.center();
            ui.painter().circle_filled(m - vec2(0., 42.), 36., t.hover);
            center(
                ui,
                Rect::from_center_size(m - vec2(0., 42.), vec2(60., 60.)),
                ic::FILE_MAGNIFYING_GLASS,
                35.,
                t.accent,
            );
            ui.painter().text(
                m + vec2(0., 18.),
                Align2::CENTER_CENTER,
                "Select a file to preview",
                bold(16.),
                t.text,
            );
            ui.painter().text(
                m + vec2(0., 45.),
                Align2::CENTER_CENTER,
                "Press Space for a larger view",
                font(13.),
                t.muted,
            );
            return;
        };
        let window_buttons =
            if large && self.custom_frame && !ui.input(|i| i.viewport().fullscreen == Some(true)) {
                3. * 46.
            } else {
                0.
            };
        let standalone = large && self.peek && window_buttons > 0.;
        let controls = r.right() - window_buttons + if standalone { 37. } else { 0. };
        let height = if large { 43. } else { 34. };
        let cy = y + height / 2.;
        let mut previous = false;
        let mut next = false;
        if large {
            line(ui, rect(x, y, w, height), t.rail);
            self.caption(ui, t, rect(x + 40., y, controls - x - 210., height));
            previous = tool(
                ui,
                t,
                rect(controls - 157., cy - 15., 30., 30.),
                ic::CARET_LEFT,
                "Previous file",
                false,
                p.current != Some(0),
            );
            next = tool(
                ui,
                t,
                rect(controls - 122., cy - 15., 30., 30.),
                ic::CARET_RIGHT,
                "Next file",
                false,
                p.current.unwrap() + 1 < p.items.len(),
            );
        }
        if previous || next {
            self.tabs[self.active].step(if next { 1 } else { -1 }, false);
            return;
        }
        file_icon(ui, rect(x + 13., cy - 9., 18., 18.), e, t);
        let title = rect(
            x + 39.,
            y,
            controls - x - if large { 215. } else { 154. },
            height,
        );
        text(
            ui,
            title,
            &e.name,
            bold(if large { 14.5 } else { 13.5 }),
            t.text,
        );
        if !large {
            ui.interact(title, Id::new("preview file"), Sense::hover())
                .on_hover_text(e.path.display().to_string());
        }
        if tool(
            ui,
            t,
            rect(
                controls - if large { 86. } else { 108. },
                cy - 14.,
                28.,
                28.,
            ),
            ic::ARROW_SQUARE_OUT,
            "Open   Enter",
            false,
            true,
        ) {
            *a = Action::Open
        }
        if !large
            && tool(
                ui,
                t,
                rect(controls - 74., cy - 14., 28., 28.),
                ic::ARROWS_OUT_SIMPLE,
                "Quick preview   Space",
                false,
                true,
            )
        {
            *a = Action::Quick
        }
        if !standalone
            && tool(
                ui,
                t,
                rect(controls - if large { 49. } else { 39. }, cy - 14., 28., 28.),
                if large && !self.peek {
                    ic::ARROWS_IN_SIMPLE
                } else {
                    ic::X
                },
                if large && !self.peek {
                    "Back to files   Esc"
                } else if large {
                    "Close preview   Esc"
                } else {
                    "Hide preview   Alt+P"
                },
                false,
                true,
            )
        {
            *a = if large {
                Action::Quick
            } else {
                Action::TogglePreview
            }
        }
        line(ui, rect(x, y + height - 1., w, 1.), t.line);
        let view = &mut self.view;
        let key = Key::new(e, 0, false, self.prefs.hidden);
        if view.key.as_ref() != Some(&key) {
            *view = Viewer {
                key: Some(key.clone()),
                zoom: 1.,
                ..Default::default()
            }
        }
        let key = if view.page == 0 {
            key
        } else {
            Key::new(e, view.page, false, self.prefs.hidden)
        };
        let top = y + height;
        let footer = if large { 0. } else { 64. };
        let stage = rect(x + 1., top, w - 1., (r.bottom() - top - footer).max(52.));
        line(
            ui,
            stage,
            if self.prefs.dark {
                rgb(0x202020)
            } else {
                t.stage
            },
        );
        let mut body = child(
            ui,
            "preview body",
            stage.shrink(if e.kind() == "Model" { 2. } else { 9. }),
        );
        let mut detail = String::new();
        let manual = self.prefs.manual_preview && !large;
        let content = if manual {
            self.depot.cached(&key)
        } else {
            self.depot.get(&key)
        };
        match content {
            None if manual => {
                file_icon(
                    ui,
                    Rect::from_center_size(stage.center() - vec2(0., 24.), vec2(52., 52.)),
                    e,
                    t,
                );
                let rr = Rect::from_center_size(stage.center() + vec2(0., 32.), vec2(187., 35.));
                if body
                    .put(rr, Button::new("Press Space to preview"))
                    .clicked()
                {
                    *a = Action::Quick
                }
            }
            None => {
                loading_ring(&body, stage.center(), 13., t.accent);
            }
            Some(Content::Picture(img, pages)) => {
                let bar = rect(
                    stage.left() + 5.,
                    stage.bottom() - 41.,
                    stage.width() - 10.,
                    35.,
                );
                let bounds = rect(
                    stage.left() + 5.,
                    stage.top() + 5.,
                    stage.width() - 10.,
                    stage.height() - 51.,
                );
                let response = body
                    .interact(bounds, Id::new("pan picture"), Sense::click_and_drag())
                    .on_hover_cursor(CursorIcon::Grab);
                if response.hovered() {
                    view.zoom = (view.zoom
                        * body.input(|i| (i.raw_scroll_delta.y * 0.003).exp() * i.zoom_delta()))
                    .clamp(0.1, 16.)
                }
                if response.double_clicked() {
                    view.zoom = 1.;
                    view.offset = Vec2::ZERO
                }
                view.offset += response.drag_delta();
                let image = fitted(img.size_vec2(), bounds);
                let size = image.size() * view.zoom;
                let lim = (size - bounds.size()).max(Vec2::ZERO) * 0.5;
                view.offset = view.offset.clamp(-lim, lim);
                let image = Rect::from_center_size(bounds.center() + view.offset, size);
                let painter = ui.painter_at(bounds);
                if e.ext == "pdf" {
                    painter.rect_filled(image, 0., Color32::WHITE);
                }
                painter.image(img.id(), image, rect(0., 0., 1., 1.), Color32::WHITE);
                let mut bx = bar.right() - 115.;
                if *pages > 1 {
                    if tool(
                        ui,
                        t,
                        rect(bar.left(), bar.top(), 28., 31.),
                        ic::CARET_LEFT,
                        "Previous page",
                        false,
                        view.page > 0,
                    ) {
                        view.page -= 1;
                        view.zoom = 1.;
                        view.offset = Vec2::ZERO
                    }
                    center(
                        ui,
                        rect(bar.left() + 28., bar.top(), 60., 31.),
                        &format!("{} / {pages}", view.page + 1),
                        12.,
                        t.soft,
                    );
                    if tool(
                        ui,
                        t,
                        rect(bar.left() + 88., bar.top(), 28., 31.),
                        ic::CARET_RIGHT,
                        "Next page",
                        false,
                        view.page + 1 < *pages,
                    ) {
                        view.page += 1;
                        view.zoom = 1.;
                        view.offset = Vec2::ZERO
                    }
                    detail = format!("{pages} pages");
                } else {
                    bx = bar.center().x - 57.;
                    detail = if matches!(e.kind(), "Video" | "Audio") {
                        "Cover image".into()
                    } else {
                        format!("{} × {} px", img.size()[0], img.size()[1])
                    };
                }
                if tool(
                    ui,
                    t,
                    rect(bx, bar.top(), 30., 31.),
                    ic::MINUS,
                    "Zoom out",
                    false,
                    true,
                ) {
                    view.zoom = (view.zoom / 1.25).max(0.1)
                }
                let scale = rect(bx + 29., bar.top(), 56., 31.);
                center(ui, scale, &format!("{:.0}%", view.zoom * 100.), 13., t.soft);
                if ui
                    .interact(scale, Id::new("fit image"), Sense::click())
                    .on_hover_text("Fit preview")
                    .clicked()
                {
                    view.zoom = 1.;
                    view.offset = Vec2::ZERO
                }
                if tool(
                    ui,
                    t,
                    rect(bx + 85., bar.top(), 30., 31.),
                    ic::PLUS,
                    "Zoom in",
                    false,
                    true,
                ) {
                    view.zoom = (view.zoom * 1.25).min(16.)
                }
            }
            Some(Content::Model(m)) => mesh::show(&mut body, m, &mut view.model),
            Some(Content::Text(s)) => {
                let wrap = !matches!(e.kind(), "Code" | "Sheet" | "Archive");
                let scroll = if wrap {
                    ScrollArea::vertical()
                } else {
                    ScrollArea::both()
                };
                scroll.id_salt(("document", &key)).show(&mut body, |u| {
                    let mut txt = RichText::new(if s.is_empty() {
                        "Empty file"
                    } else {
                        s.as_str()
                    })
                    .color(t.soft)
                    .size(if large { 16. } else { 13.5 });
                    if !wrap {
                        txt = txt.monospace()
                    }
                    let label = Label::new(txt).selectable(true);
                    u.add(if wrap { label.wrap() } else { label.extend() });
                });
            }
            Some(Content::Folder(list, more)) => {
                detail = format!("{}{} items", list.len(), if *more { "+" } else { "" });
                if list.is_empty() {
                    center(ui, stage, "This folder is empty", 14., t.muted)
                }
                ScrollArea::vertical()
                    .id_salt(("folder", &key))
                    .show(&mut body, |u| {
                        for item in list {
                            let (rr, res) = u.allocate_exact_size(
                                vec2(u.available_width(), 28.),
                                Sense::hover(),
                            );
                            file_icon(u, rect(rr.left() + 4., rr.top() + 6., 16., 16.), item, t);
                            text(
                                u,
                                rect(rr.left() + 30., rr.top(), rr.width() - 34., 28.),
                                &item.name,
                                font(13.),
                                t.soft,
                            );
                            res.on_hover_text(&item.name);
                        }
                    });
            }
            Some(Content::Unavailable(s)) => {
                file_icon(
                    ui,
                    Rect::from_center_size(stage.center() - vec2(0., 30.), vec2(48., 48.)),
                    e,
                    t,
                );
                let galley =
                    ui.painter()
                        .layout(s.clone(), font(13.), t.muted, stage.width() - 40.);
                body.painter().galley(
                    stage.center() + vec2(-galley.size().x / 2., 10.),
                    galley,
                    t.muted,
                );
            }
        }
        if !large {
            let below = stage.bottom();
            line(ui, rect(x, below, w, 1.), t.line);
            let desc = if e.folder {
                "File folder".to_string()
            } else if e.ext.is_empty() {
                format!("{}   ·   {}", e.kind(), size(e.len))
            } else {
                format!("{}   ·   {}", e.ext.to_uppercase(), size(e.len))
            };
            if !detail.is_empty() {
                detail = format!("   ·   {detail}")
            }
            text(
                ui,
                rect(x + 15., below + 6., w - 65., 24.),
                &format!("{desc}{detail}"),
                font(13.),
                t.soft,
            );
            let date_text = format!("Modified   {}", date(e.modified));
            text(
                ui,
                rect(x + 15., below + 28., w - 62., 24.),
                &date_text,
                font(12.5),
                t.muted,
            );
            if tool(
                ui,
                t,
                rect(r.right() - 45., below + 15., 32., 32.),
                ic::INFO,
                "Properties   Alt+Enter",
                false,
                true,
            ) {
                *a = Action::Properties
            }
        }
    }
}
