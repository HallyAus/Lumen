use super::{
    catalog::{basename, date, size},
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
                center(ui, r, "Opening…", 15., t.soft);
                return;
            }
            let rr = rect(x + 15., y + 9., w - 30., 34.);
            text(ui, rr, "Preview", bold(15.), t.text);
            if tool(
                ui,
                t,
                rect(r.right() - 42., y + 9., 30., 30.),
                ic::X,
                "Hide preview   Alt+P",
                false,
                true,
            ) {
                *a = Action::TogglePreview
            }
            let m = r.center();
            ui.painter().circle_filled(m - vec2(0., 42.), 36., t.active);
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
        let mut top = y + 50.;
        if large {
            line(ui, rect(x, y, w, 60.), t.rail);
            file_icon(ui, rect(x + 18., y + 17., 27., 27.), e, t);
            text(
                ui,
                rect(x + 59., y + 5., w - 222., 29.),
                &e.name,
                bold(17.),
                t.text,
            );
            text(
                ui,
                rect(x + 59., y + 30., w - 222., 21.),
                &format!(
                    "{}   ·   {}    ·    {}",
                    e.kind(),
                    size(e.len),
                    date(e.modified)
                ),
                font(12.5),
                t.muted,
            );
            if tool(
                ui,
                t,
                rect(r.right() - 164., y + 13., 34., 34.),
                ic::CARET_LEFT,
                "Previous file",
                false,
                p.current != Some(0),
            ) {
                self.tabs[self.active].step(-1, false);
                return;
            }
            if tool(
                ui,
                t,
                rect(r.right() - 126., y + 13., 34., 34.),
                ic::CARET_RIGHT,
                "Next file",
                false,
                p.current.unwrap() + 1 < p.items.len(),
            ) {
                self.tabs[self.active].step(1, false);
                return;
            }
            if tool(
                ui,
                t,
                rect(r.right() - 88., y + 13., 34., 34.),
                ic::ARROW_SQUARE_OUT,
                "Open file   Enter",
                false,
                true,
            ) {
                *a = Action::Open
            }
            if tool(
                ui,
                t,
                rect(r.right() - 47., y + 13., 34., 34.),
                ic::X,
                "Close   Esc",
                false,
                true,
            ) {
                *a = Action::Quick
            }
            top = y + 61.;
        } else {
            text(
                ui,
                rect(x + 18., y + 6., w - 120., 37.),
                "Preview",
                bold(15.),
                t.text,
            );
            if tool(
                ui,
                t,
                rect(r.right() - 78., y + 9., 31., 31.),
                ic::ARROWS_OUT_SIMPLE,
                "Quick preview   Space",
                false,
                true,
            ) {
                *a = Action::Quick
            }
            if tool(
                ui,
                t,
                rect(r.right() - 42., y + 9., 30., 30.),
                ic::X,
                "Hide preview   Alt+P",
                false,
                true,
            ) {
                *a = Action::TogglePreview
            }
        }
        let pad = if large { 8. } else { 16. };
        let footer = if large {
            8.
        } else {
            (r.height() * 0.36).clamp(110., 200.)
        };
        let stage = rect(
            x + pad,
            top,
            w - pad * 2.,
            (r.bottom() - top - footer).max(92.),
        );
        ui.painter().rect_filled(stage, 9., t.stage);
        let mut body = child(ui, "preview body", stage.shrink(7.));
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
                body.put(
                    Rect::from_center_size(stage.center(), vec2(32., 32.)),
                    Spinner::new().color(t.accent),
                );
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
            let below = stage.bottom() + 10.;
            let rr = rect(x + 18., below, w - 36., 33.);
            text(ui, rr, &e.name, bold(16.), t.text);
            ui.interact(rr, Id::new("preview name"), Sense::hover())
                .on_hover_text(e.path.display().to_string());
            let mut desc = e.kind().to_owned();
            if !e.ext.is_empty() {
                desc = format!("{}   ·   {}", e.ext.to_uppercase(), size(e.len))
            }
            let mut off = below + 35.;
            for (label, value) in [
                ("Type", desc),
                ("Modified", date(e.modified)),
                ("Preview", detail),
                (
                    "Location",
                    e.path.parent().map(basename).unwrap_or_default(),
                ),
            ] {
                if value.is_empty() || off + 23. > r.bottom() - 49. {
                    continue;
                }
                text(ui, rect(x + 18., off, 74., 24.), label, font(13.), t.muted);
                text(
                    ui,
                    rect(x + 98., off, w - 110., 24.),
                    &value,
                    font(13.),
                    t.soft,
                );
                off += 24.;
            }
            let open = rect(x + 17., r.bottom() - 46., w - 77., 33.);
            let res = ui
                .interact(open, Id::new("open item"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            ui.painter()
                .rect_filled(open, 7., if res.hovered() { t.active } else { t.hover });
            center(
                ui,
                open,
                if e.folder { "Open folder" } else { "Open file" },
                14.,
                t.accent,
            );
            if res.clicked() {
                *a = Action::Open
            }
            if tool(
                ui,
                t,
                rect(r.right() - 50., r.bottom() - 46., 34., 33.),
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
