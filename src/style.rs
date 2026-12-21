use crate::catalog::Entry;
use egui::*;
use egui_phosphor::regular as ic;
pub fn rgb(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub rail: Color32,
    pub line: Color32,
    pub text: Color32,
    pub soft: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub active: Color32,
    pub hover: Color32,
    pub stage: Color32,
}
impl Palette {
    pub fn new(dark: bool) -> Self {
        let c = |a, b| rgb(if dark { b } else { a });
        Self {
            bg: c(0xffffff, 0x202020),
            rail: c(0xf4f6fa, 0x191919),
            line: c(0xe6e8eb, 0x373737),
            text: c(0x202124, 0xf3f3f3),
            soft: c(0x363b43, 0xdadada),
            muted: c(0x5c626f, 0xbdbdbd),
            accent: c(0x0067c0, 0x69c5f8),
            active: c(0xdceefe, 0x334555),
            hover: c(0xeff2f5, 0x303030),
            stage: c(0xf8f9fb, 0x252525),
        }
    }
}
pub fn fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    for (name, path) in [
        ("ui", "segoeui.ttf"),
        ("fluent", "SegoeIcons.ttf"),
        ("strong", "seguisb.ttf"),
        ("symbols", "seguisym.ttf"),
        ("cjk", "msyh.ttc"),
        ("japan", "meiryo.ttc"),
        ("hangul", "malgun.ttf"),
    ] {
        let dir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        if let Ok(b) = std::fs::read(std::path::PathBuf::from(dir).join("Fonts").join(path)) {
            f.font_data
                .insert(name.into(), FontData::from_owned(b).into());
            if name == "fluent" {
                f.families
                    .insert(FontFamily::Name("Fluent".into()), vec!["fluent".into()]);
            } else if name == "ui" {
                f.families
                    .get_mut(&FontFamily::Proportional)
                    .unwrap()
                    .insert(0, name.into())
            } else if name != "strong" {
                for keys in f.families.values_mut() {
                    keys.push(name.into())
                }
            }
        }
    }
    if !f.font_data.contains_key("fluent") {
        f.families.insert(
            FontFamily::Name("Fluent".into()),
            f.families[&FontFamily::Proportional].clone(),
        );
    }
    egui_phosphor::add_to_fonts(&mut f, egui_phosphor::Variant::Regular);
    let mut titles = f.families[&FontFamily::Proportional].clone();
    if f.font_data.contains_key("strong") {
        titles.insert(0, "strong".into())
    }
    f.families.insert(FontFamily::Name("title".into()), titles);
    ctx.set_fonts(f);
}
pub fn theme(ctx: &Context, dark: bool) {
    let t = Palette::new(dark);
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.panel_fill = t.bg;
    v.window_fill = t.bg;
    v.extreme_bg_color = t.stage;
    v.window_stroke = Stroke::new(1.0f32, t.line);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0f32, t.line);
    v.widgets.noninteractive.fg_stroke.color = t.text;
    v.widgets.inactive.fg_stroke.color = t.soft;
    v.widgets.inactive.weak_bg_fill = t.hover;
    v.widgets.hovered.weak_bg_fill = t.active;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0f32, t.accent);
    v.widgets.active.fg_stroke.color = t.accent;
    v.selection.bg_fill = if dark { rgb(0x345571) } else { rgb(0xb5defb) };
    v.selection.stroke.color = t.text;
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(9);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.text_styles.insert(TextStyle::Body, font(14.));
        s.text_styles.insert(TextStyle::Button, font(14.));
        s.text_styles.insert(TextStyle::Heading, bold(19.));
        s.text_styles.insert(TextStyle::Small, font(12.));
        s.spacing.menu_margin = Margin::same(8);
        s.spacing.item_spacing = vec2(6., 5.);
        s.spacing.interact_size.y = 28.;
        s.spacing.button_padding = vec2(8., 4.);
        s.spacing.scroll = style::ScrollStyle::thin();
        s.visuals.interact_cursor = Some(CursorIcon::PointingHand);
    });
}
pub fn font(h: f32) -> FontId {
    FontId::proportional(h)
}
pub fn bold(h: f32) -> FontId {
    FontId::new(h, FontFamily::Name("title".into()))
}
pub fn text(ui: &Ui, r: Rect, msg: &str, f: FontId, color: Color32) {
    if r.width() <= 2. || r.height() <= 1. {
        return;
    }
    let g = ui.painter().layout_no_wrap(msg.into(), f.clone(), color);
    let val = if g.size().x > r.width() {
        let mut job = egui::text::LayoutJob::simple_singleline(msg.into(), f, color);
        job.wrap.max_width = r.width();
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        ui.painter().layout_job(job)
    } else {
        g
    };
    ui.painter_at(r)
        .galley(r.left_center() - vec2(0., val.size().y * 0.5), val, color);
}
pub fn center(ui: &Ui, r: Rect, msg: &str, size: f32, color: Color32) {
    ui.painter_at(r)
        .text(r.center(), Align2::CENTER_CENTER, msg, font(size), color);
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w.max(0.), h.max(0.)))
}
pub fn child(ui: &mut Ui, id: impl std::hash::Hash, r: Rect) -> Ui {
    let mut inner = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(r)
            .layout(Layout::top_down(Align::Min)),
    );
    inner.set_clip_rect(ui.clip_rect().intersect(r));
    inner
}
pub fn line(ui: &Ui, r: Rect, c: Color32) {
    ui.painter().rect_filled(r, 0., c);
}
pub fn tool(
    ui: &mut Ui,
    t: Palette,
    r: Rect,
    icon: &str,
    tip: &str,
    on: bool,
    enabled: bool,
) -> bool {
    let a = ui.interact(
        r,
        ui.id().with((tip, r.left() as i32, r.top() as i32)),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if on || enabled && a.hovered() {
        ui.painter()
            .rect_filled(r, 6., if on { t.active } else { t.hover });
    }
    center(
        ui,
        r,
        icon,
        18.,
        if !enabled {
            t.muted.gamma_multiply(0.5)
        } else if on {
            t.accent
        } else {
            t.soft
        },
    );
    a.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, tip));
    if enabled {
        a.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tip)
            .clicked()
    } else {
        false
    }
}
pub fn file_color(e: &Entry, t: Palette) -> Color32 {
    if e.ext == "pdf" {
        return rgb(0xe4505b);
    }
    match e.kind() {
        "Image" => rgb(0x9459df),
        "Model" => rgb(0x14998d),
        "Document" => rgb(0x3783dc),
        "Sheet" => rgb(0x249666),
        "Archive" => rgb(0xc48727),
        "Audio" | "Video" => rgb(0xd64d8d),
        "Code" => rgb(0x5774db),
        _ => t.muted,
    }
}
pub fn file_glyph(e: &Entry) -> &'static str {
    if e.ext == "pdf" {
        return ic::FILE_PDF;
    }
    match e.kind() {
        "Image" => ic::FILE_IMAGE,
        "Model" => ic::CUBE,
        "Document" => ic::FILE_DOC,
        "Sheet" => ic::FILE_XLS,
        "Archive" => ic::FILE_ZIP,
        "Audio" => ic::FILE_AUDIO,
        "Video" => ic::FILE_VIDEO,
        "Text" => ic::FILE_TEXT,
        "Code" => ic::FILE_CODE,
        "Folder" => ic::FOLDER,
        "Application" => ic::APP_WINDOW,
        "Shortcut" => ic::ARROW_SQUARE_OUT,
        _ => ic::FILE,
    }
}
pub fn folder(ui: &Ui, r: Rect) {
    let w = r.width().min(r.height());
    let x = r.center().x - w * 0.5;
    let y = r.center().y - w * 0.39;
    let p = ui.painter();
    p.rect_filled(rect(x, y, w * 0.49, w * 0.32), w * 0.085, rgb(0xeaa531));
    p.rect_filled(rect(x, y + w * 0.12, w, w * 0.65), w * 0.09, rgb(0xeaa531));
    p.rect_filled(
        rect(x + w * 0.058, y + w * 0.20, w * 0.884, w * 0.34),
        w * 0.04,
        rgb(0xfff1c4),
    );
    p.rect_filled(
        rect(x, y + w * 0.273, w, w * 0.525),
        w * 0.085,
        rgb(0xffc44e),
    );
}
pub fn file_icon(ui: &Ui, r: Rect, e: &Entry, t: Palette) {
    if r.width() <= 32. && crate::icons::paint(ui, r, if e.folder { "dir" } else { &e.ext }) {
    } else if e.folder {
        folder(ui, r)
    } else {
        center(
            ui,
            r.expand(2.),
            file_glyph(e),
            r.height() * 1.04,
            file_color(e, t),
        )
    }
    if e.offline() {
        center(
            ui,
            Rect::from_center_size(r.right_bottom(), vec2(16., 16.)),
            ic::CLOUD,
            13.,
            t.accent,
        )
    }
}
pub fn fitted(size: Vec2, r: Rect) -> Rect {
    Rect::from_center_size(
        r.center(),
        size * (r.width() / size.x).min(r.height() / size.y),
    )
}
pub fn paint_image(ui: &Ui, id: TextureId, r: Rect) {
    ui.painter()
        .image(id, r, rect(0., 0., 1., 1.), Color32::WHITE);
}
pub fn focus_all(ui: &Ui, response: &Response, s: &str, n: Option<usize>) {
    use egui::text::{CCursor, CCursorRange};
    response.request_focus();
    if let Some(mut st) = TextEdit::load_state(ui.ctx(), response.id) {
        st.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(0),
            CCursor::new(n.unwrap_or_else(|| s.chars().count())),
        )));
        st.store(ui.ctx(), response.id)
    }
}

/// File workers wake the UI directly on completion. Avoid running a continuous
/// uncapped frame loop just to animate a loading indicator in the meantime.
pub fn loading_ring(ui: &Ui, center: Pos2, radius: f32, color: Color32) {
    let phase = ui.input(|i| i.time as f32) * 5.;
    let points = (0..=24).map(|i| center + Vec2::angled(phase + i as f32 * 0.18) * radius);
    ui.painter()
        .add(Shape::line(points.collect(), Stroke::new(2.4_f32, color)));
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));
}
