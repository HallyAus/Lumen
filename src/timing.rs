//! Opt-in benchmark for the synthetic Studio folder. Only aggregate timings and
//! pixel checks leave memory. Screenshots are never saved.
use crate::{
    catalog::Pane,
    depot::{Content, Depot, Key},
    preview,
};
use egui::{ColorImage, Context, Event, LayerId, Rect, Shape, UserData, ViewportCommand};
use std::{
    fs::File,
    io::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

const FILES: [&str; 7] = [
    "Studio notes.txt",
    "Cape at dusk.svg",
    "Colour guide.pdf",
    "Drive coupling.stl",
    "Cover brief.docx",
    "Print sizes.xlsx",
    "Artwork pack.zip",
];
const REPEATS: usize = 5;

struct Capture {
    region: Rect,
    scale: f32,
    submit_ms: f64,
}

struct Sample {
    submit_ms: f64,
    readback_ms: f64,
    contrast: u8,
}

pub struct Timing {
    out: PathBuf,
    started: Instant,
    selected: Option<(Instant, Key)>,
    pending: Option<Capture>,
    rows: Vec<Sample>,
    finished: bool,
    size: [usize; 2],
}

impl Timing {
    pub fn new(out: PathBuf) -> Self {
        Self {
            out,
            started: Instant::now(),
            selected: None,
            pending: None,
            rows: Vec::new(),
            finished: false,
            size: [0; 2],
        }
    }

    pub fn update(&mut self, ctx: &Context, pane: &mut Pane, depot: &mut Depot) {
        if self.finished {
            return;
        }
        if !preview::is_local(&self.out)
            || self.out.extension().is_none_or(|e| e != "md")
            || self
                .out
                .file_name()
                .is_none_or(|n| n.to_string_lossy().contains(':'))
            || self.out.exists()
        {
            self.finished = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let report = match self.tick(ctx, pane, depot) {
            Ok(false) => {
                ctx.request_repaint_after(Duration::from_millis(40));
                return;
            }
            Ok(true) => self.report(),
            Err(reason) => format!(
                "# Lumen preview benchmark\n\nIncomplete at {}. {}\n\n{} frames passed before stopping.\n",
                FILES[self.rows.len() % FILES.len()], reason, self.rows.len()
            ),
        };
        self.finished = true;
        if let Err(e) = File::create_new(&self.out).and_then(|mut f| f.write_all(report.as_bytes()))
        {
            eprintln!("Cannot save benchmark results. {e}");
        }
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn tick(
        &mut self,
        ctx: &Context,
        pane: &mut Pane,
        depot: &mut Depot,
    ) -> Result<bool, &'static str> {
        let step = self.rows.len();
        let name = FILES[step % FILES.len()];
        if self.started.elapsed() > Duration::from_secs(60) {
            return Err("The run exceeded one minute.");
        }
        if pane.loading() || pane.fresh {
            return Ok(false);
        }
        if !preview::is_local(&pane.path)
            || pane.path.file_name().is_none_or(|n| n != "Studio")
            || !pane.query.is_empty()
            || pane.error.is_some()
        {
            return Err("Open the local synthetic Studio folder without a search filter.");
        }
        let Some((start, selected)) = &self.selected else {
            if ctx.will_discard() {
                return Ok(false);
            }
            let index = pane
                .items
                .iter()
                .position(|e| {
                    e.name == name
                        && e.path.parent() == Some(&pane.path)
                        && !e.folder
                        && !e.offline()
                        && e.attrs & 0x400 == 0
                })
                .ok_or("The required local sample was unavailable.")?;
            if step == 0 {
                depot.clear();
            }
            let key = Key::new(&pane.items[index], 0, false, false);
            if step >= FILES.len() && depot.get(&key).is_none() {
                return Err("A repeated selection was absent from the preview cache.");
            }
            // Never issue an early fetch for a first visit. The normal viewer
            // requests the selected item on the next frame.
            let now = Instant::now();
            pane.select(index, false, false);
            pane.scroll = true;
            self.selected = Some((now, key));
            ctx.request_repaint();
            return Ok(false);
        };
        if start.elapsed() > Duration::from_secs(10) {
            return Err(if self.pending.is_some() {
                "The preview was submitted but the screenshot event did not arrive."
            } else {
                "No matching drawing was observed. Check that the preview pane is visible."
            });
        }
        if pane
            .entry()
            .is_none_or(|e| Key::new(e, 0, false, false) != *selected)
        {
            return Err("The current selection or sample changed during capture.");
        }
        if let Some(request) = &self.pending {
            let screenshot = ctx.input(|input| {
                input.events.iter().find_map(|event| match event {
                    Event::Screenshot {
                        image, user_data, ..
                    } if user_data.data.as_deref()?.downcast_ref::<usize>() == Some(&step) => {
                        Some(image.clone())
                    }
                    _ => None,
                })
            });
            let Some(image) = screenshot else {
                return Ok(false);
            };
            let readback_ms = start.elapsed().as_secs_f64() * 1000.;
            if step != 0 && self.size != image.size {
                return Err("The viewport size changed during the run.");
            }
            self.size = image.size;
            let contrast = region_contrast(&image, request.region, request.scale)
                .ok_or("The matching preview region was blank or too small.")?;
            self.rows.push(Sample {
                submit_ms: request.submit_ms,
                readback_ms,
                contrast,
            });
            self.selected = None;
            self.pending = None;
            ctx.request_repaint();
            return Ok(self.rows.len() == FILES.len() * (REPEATS + 1));
        }
        if ctx.will_discard() {
            return Ok(false);
        }
        let Some(content) = depot.get(selected) else {
            return Ok(false);
        };
        let Some(region) = painted_region(ctx, content)? else {
            return Ok(false);
        };
        self.pending = Some(Capture {
            region,
            scale: ctx.pixels_per_point(),
            submit_ms: start.elapsed().as_secs_f64() * 1000.,
        });
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::new(step)));
        ctx.request_repaint();
        Ok(false)
    }

    fn report(&self) -> String {
        let mut s = format!(
            "# Lumen preview timings in the Windows app\n\n{} of {} selections passed the drawing and pixel checks at {} × {} pixels. Each file was selected once with an empty preview cache for that item and {REPEATS} more times with its cached data verified.\n\n",
            self.rows.len(), FILES.len() * (REPEATS + 1), self.size[0], self.size[1]
        );
        s.push_str("## Time from selection to screenshot readback\n\nAll times are milliseconds. The primary measurement includes rendering, viewport readback and delivery of the screenshot event.\n\n");
        s.push_str("| Sample | First | Repeat median | Slowest repeat | Repeat samples | Minimum contrast |\n|---|---:|---:|---:|---|---:|\n");
        for (i, name) in FILES.iter().enumerate() {
            let samples: Vec<_> = self.rows.iter().skip(i).step_by(FILES.len()).collect();
            let values: Vec<_> = samples[1..].iter().map(|r| r.readback_ms).collect();
            let repeats = values
                .iter()
                .map(|v| format!("{v:.1}"))
                .collect::<Vec<_>>()
                .join(", ");
            let minimum = samples.iter().map(|r| r.contrast).min().unwrap_or(0);
            let mut sorted = values;
            sorted.sort_by(f64::total_cmp);
            s.push_str(&format!(
                "| {name} | {:.1} | {:.1} | {:.1} | {repeats} | {minimum} |\n",
                samples[0].readback_ms,
                sorted[REPEATS / 2],
                sorted[REPEATS - 1]
            ));
        }
        s.push_str("\n## Time to issue the matching drawing command\n\nThese earlier timings stop before the graphics backend renders the frame.\n\n| Sample | First (ms) | Repeat median (ms) |\n|---|---:|---:|\n");
        for (i, name) in FILES.iter().enumerate() {
            let mut repeats: Vec<_> = self
                .rows
                .iter()
                .skip(i + FILES.len())
                .step_by(FILES.len())
                .map(|r| r.submit_ms)
                .collect();
            repeats.sort_by(f64::total_cmp);
            s.push_str(&format!(
                "| {name} | {:.1} | {:.1} |\n",
                self.rows[i].submit_ms,
                repeats[REPEATS / 2]
            ));
        }
        s.push_str("\n## Method\n\nThe app waited for the synthetic Studio directory to load, cleared the preview cache once and then selected files in table order. Timing began immediately before each programmatic selection at the end of a frame. The normal preview pane handled loading on subsequent frames. The 3D viewer submits an OpenGL draw callback when available.\n\nEach capture required the selected file's content in the cache and a visible paint command for its texture, model render or exact text. A unique tag matched the returned frame. The preview region needed at least 32 pixels on each side of a brightness gap of 24 on a scale of 0 to 255. The last column shows the smallest observed gap across all visits. This catches blank previews, without checking every detail. No screenshots were saved.\n\nThe Windows file cache was left intact. The figures exclude startup, directory scanning and pixel analysis. They include the extra screenshot work and do not measure monitor latency or compare against Windows Explorer.\n");
        s.push_str(&format!(
            "\n## Renderer\n\n{}
",
            crate::mesh::gpu_info()
        ));
        s
    }
}

fn painted_region(ctx: &Context, content: &Content) -> Result<Option<Rect>, &'static str> {
    let (texture, text) = match content {
        Content::Picture(image, _) => (Some(image.id()), None),
        Content::Text(s) if !s.trim().is_empty() => (None, Some(s.as_str())),
        Content::Model(_) => {
            // CPU fallback publishes a texture. The hardware path uses
            // a paint callback, checked against its completed frame below.
            let manager = ctx.tex_manager();
            let textures = manager.read();
            let id = textures
                .allocated()
                .find(|(_, m)| m.name == "model")
                .map(|(id, _)| *id);
            (id, None)
        }
        _ => return Err("The sample did not produce usable preview data."),
    };
    let gpu = matches!(content,Content::Model(m) if m.gpu_ready());
    Ok(ctx.graphics(|graphics| {
        graphics
            .get(LayerId::background())?
            .all_entries()
            .find_map(|entry| {
                let matches = match &entry.shape {
                    Shape::Callback(c) => gpu && c.callback.is::<eframe::egui_glow::CallbackFn>(),
                    Shape::Text(galley) => Some(galley.galley.text()) == text,
                    Shape::Mesh(m) => Some(m.texture_id) == texture,
                    _ => false,
                };
                if !matches {
                    return None;
                }
                let region = entry
                    .shape
                    .visual_bounding_rect()
                    .intersect(entry.clip_rect);
                (region.width() > 12. && region.height() > 8.).then_some(region)
            })
    }))
}

fn region_contrast(image: &ColorImage, region: Rect, scale: f32) -> Option<u8> {
    let [w, h] = image.size;
    let left = (region.left() * scale).ceil() as usize;
    let top = (region.top() * scale).ceil() as usize;
    let right = ((region.right() * scale).floor() as usize).min(w);
    let bottom = ((region.bottom() * scale).floor() as usize).min(h);
    if left >= right || top >= bottom {
        return None;
    }
    let mut histogram = [0usize; 256];
    for y in top..bottom {
        for p in &image.pixels[y * w + left..y * w + right] {
            let tone = (p.r() as usize * 3 + p.g() as usize * 6 + p.b() as usize) / 10;
            histogram[tone] += 1;
        }
    }
    let mut count = 0;
    let low = histogram.iter().position(|n| {
        count += n;
        count >= 32
    })?;
    count = 0;
    let high = histogram.iter().rposition(|n| {
        count += n;
        count >= 32
    })?;
    let range = high.saturating_sub(low);
    (range >= 24).then_some(range as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, Color32};

    #[test]
    fn contrast_uses_only_the_painted_region_and_display_scale() {
        let mut image = ColorImage::filled([120, 100], Color32::WHITE);
        let area = Rect::from_min_max(pos2(20., 20.), pos2(50., 40.));
        image.pixels[..1200].fill(Color32::BLACK);
        assert_eq!(region_contrast(&image, area, 2.), None);
        image.pixels[6000 + 40..6000 + 71].fill(Color32::BLACK);
        assert_eq!(region_contrast(&image, area, 2.), None);
        image.pixels[6071] = Color32::BLACK;
        assert_eq!(region_contrast(&image, area, 2.), Some(255));
    }
}
