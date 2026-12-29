//! Local model previews. Components stay inside the package. The viewer never
//! resolves sidecar files, material textures or network references.
use glam::{Mat4, Quat, Vec3};
use quick_xml::{
    events::{BytesStart, Event},
    Reader,
};
use std::{
    collections::HashMap,
    fs::File,
    io::{Cursor, Read},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
    thread::JoinHandle,
};
use zip::ZipArchive;

mod gpu;
pub use gpu::{gpu_info, prune, shutdown};

const MAX_FILE: u64 = 128 * 1024 * 1024;
const MAX_XML: u64 = 192 * 1024 * 1024;
const MAX_FACES: usize = 1_500_000;
const MAX_OBJECTS: usize = 16_384;
// Reserve one RGBA image of at most 6.25 MiB in the depot's existing budget.
const MAX_CACHED_PIXELS: usize = 1280 * 1280;
const LIMIT: &str = "This model exceeds the interactive preview limit.";
const INVALID: &str = "Invalid or unsupported model geometry.";
type Result<T> = std::result::Result<T, String>;

struct Face {
    p: [Vec3; 3],
    normal: Vec3,
}

pub struct Mesh {
    faces: Arc<Vec<Face>>,
    dimensions: Vec3,
    units: &'static str,
    // The file worker also prepares the interleaved GPU vertex stream. Only
    // an egui paint callback may allocate or populate OpenGL resources.
    geometry: Option<Arc<gpu::Geometry>>,
    // The mesh owns the only persistent handle. Refreshing or evicting its
    // depot entry also releases the texture. Rotating never modifies it.
    default_frame: OnceLock<(Frame, egui::TextureHandle)>,
}

impl Mesh {
    pub fn bytes(&self) -> usize {
        self.faces.capacity() * std::mem::size_of::<Face>()
            + self.geometry.as_ref().map_or(0, |g| g.bytes())
            + 4 * MAX_CACHED_PIXELS
    }

    pub fn gpu_ready(&self) -> bool {
        self.geometry.as_ref().is_some_and(|g| g.ready())
    }

    fn saved_texture(&self, frame: Frame) -> Option<egui::TextureId> {
        self.default_frame
            .get()
            .and_then(|(saved, texture)| (*saved == frame).then(|| texture.id()))
    }
}

#[derive(Default)]
struct Builder {
    faces: Vec<Face>,
    visited: usize,
}

impl Builder {
    fn push(&mut self, p: [Vec3; 3]) -> Result<()> {
        self.visited += 1;
        if self.visited > MAX_FACES {
            return Err(LIMIT.into());
        }
        if p.iter()
            .any(|p| !p.is_finite() || p.abs().max_element() > 1e12)
        {
            return Err(INVALID.into());
        }
        let [a, b, c] = p;
        let Some(normal) = (b - a).cross(c - a).try_normalize() else {
            return Ok(());
        };
        self.faces.push(Face { p, normal });
        Ok(())
    }

    fn finish(mut self, obj: bool) -> Result<Mesh> {
        if self.faces.is_empty() {
            return Err("No printable surface found in this file.".into());
        }
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for &point in self.faces.iter().flat_map(|f| &f.p) {
            low = low.min(point);
            high = high.max(point);
        }
        let dimensions = high - low;
        let centre = (high + low) * 0.5;
        // A sphere through actual vertices leaves less empty space around
        // rounded parts than one through the corners of their bounding box.
        let radius = self
            .faces
            .iter()
            .flat_map(|f| &f.p)
            .map(|p| p.distance_squared(centre))
            .fold(0.0_f32, f32::max)
            .sqrt();
        if radius <= 0. || !radius.is_finite() {
            return Err(INVALID.into());
        }
        let scale = radius.recip();
        // OBJ is commonly Y up. Keep reported dimensions in source order.
        let orient = |p: Vec3| if obj { Vec3::new(p.x, -p.z, p.y) } else { p };
        for face in &mut self.faces {
            face.p = face.p.map(|v| orient((v - centre) * scale));
            face.normal = orient(face.normal);
        }
        Ok(Mesh {
            faces: Arc::new(self.faces),
            dimensions,
            units: if obj { "units" } else { "mm" },
            geometry: None,
            default_frame: OnceLock::new(),
        })
    }
}

pub fn load(path: &Path) -> Result<Mesh> {
    let mut mesh = read_model(path, MAX_FILE, MAX_XML)?;
    Arc::get_mut(&mut mesh.faces).unwrap().shrink_to_fit();
    mesh.geometry = Some(Arc::new(gpu::Geometry::new(&mesh.faces)));
    Ok(mesh)
}

/// The grid uses tighter limits so a directory of large assemblies cannot
/// compete with the selected file for all available preview resources.
pub fn thumbnail(path: &Path, edge: usize) -> Result<Vec<u8>> {
    if !(1..=512).contains(&edge) {
        return Err(LIMIT.into());
    }
    let mesh = read_model(path, 16 * 1024 * 1024, 48 * 1024 * 1024)?;
    let frame = Frame {
        camera: Camera::default(),
        size: [edge * 2, edge * 2],
    };
    let image = render(&mesh.faces, frame, &AtomicBool::new(false))?;
    Ok(resolve_thumbnail(&image.pixels, edge))
}

/// The software raster has opaque fragments and transparent background.
/// Preserve coverage as alpha and return straight RGB for the texture loader.
fn resolve_thumbnail(pixels: &[egui::Color32], edge: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(edge * edge * 4);
    let stride = 2 * edge;
    for rows in pixels.chunks_exact(2 * stride) {
        for x in (0..stride).step_by(2) {
            let mut sum = [0u16; 3];
            let mut covered = 0u16;
            for i in [x, x + 1, x + stride, x + stride + 1] {
                let [r, g, b, a] = rows[i].to_array();
                if a != 0 {
                    covered += 1;
                    sum[0] += r as u16;
                    sum[1] += g as u16;
                    sum[2] += b as u16;
                }
            }
            out.extend(sum.map(|n| (n / covered.max(1)) as u8));
            out.push(((255 * covered + 2) / 4) as u8);
        }
    }
    out
}

fn read_model(path: &Path, file_limit: u64, xml_limit: u64) -> Result<Mesh> {
    let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Offline, recall on open, recall on data access.
        if meta.file_attributes() & (0x1000 | 0x40000 | 0x400000) != 0 {
            return Err("Make this model available offline to preview it.".into());
        }
    }
    if !meta.is_file() || meta.len() > file_limit {
        return Err(LIMIT.into());
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    File::open(path)
        .and_then(|f| f.take(file_limit + 1).read_to_end(&mut data))
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > file_limit {
        return Err(LIMIT.into());
    }
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "stl" => stl(&data),
        "obj" => obj(&data),
        "3mf" => package(&data, xml_limit),
        _ => Err(INVALID.into()),
    }
}

fn number(text: &str) -> Result<f32> {
    text.parse::<f32>()
        .ok()
        .filter(|f| f.is_finite())
        .ok_or_else(|| INVALID.into())
}

fn xyz<'a>(mut words: impl Iterator<Item = &'a str>) -> Result<Vec3> {
    let mut next = || number(words.next().ok_or(INVALID)?);
    Ok(Vec3::new(next()?, next()?, next()?))
}

fn stl(data: &[u8]) -> Result<Mesh> {
    let mut out = Builder::default();
    // Several binary exporters also start their 80 byte header with "solid".
    if data.len() >= 84 {
        let count = u32::from_le_bytes(data[80..84].try_into().unwrap()) as usize;
        let end = count
            .checked_mul(50)
            .and_then(|n| n.checked_add(84))
            .ok_or(LIMIT)?;
        if count != 0 && (end == data.len() || (end < data.len() && data[80..84].contains(&0))) {
            if count > MAX_FACES {
                return Err(LIMIT.into());
            }
            out.faces.reserve_exact(count);
            for row in data[84..end].as_chunks::<50>().0 {
                let f = |i| f32::from_le_bytes(row[i..i + 4].try_into().unwrap());
                let point = |i| Vec3::new(f(i), f(i + 4), f(i + 8));
                out.push([point(12), point(24), point(36)])?;
            }
            return out.finish(false);
        }
    }
    let text = std::str::from_utf8(data).map_err(|_| INVALID)?;
    let mut words = text.split_ascii_whitespace();
    let mut face = [Vec3::ZERO; 3];
    let mut i = 0;
    while let Some(word) = words.next() {
        if word.eq_ignore_ascii_case("vertex") {
            face[i] = xyz(&mut words)?;
            i += 1;
            if i == 3 {
                out.push(face)?;
                i = 0;
            }
        }
    }
    if i != 0 {
        return Err(INVALID.into());
    }
    out.finish(false)
}

fn obj(data: &[u8]) -> Result<Mesh> {
    let mut out = Builder::default();
    let mut vertices = Vec::new();
    let text = std::str::from_utf8(data).map_err(|_| INVALID)?;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let mut words = line
            .split('#')
            .next()
            .unwrap_or("")
            .split_ascii_whitespace();
        match words.next() {
            Some("v") => {
                if vertices.len() >= MAX_FACES * 2 {
                    return Err(LIMIT.into());
                }
                vertices.push(xyz(words)?);
            }
            Some("f") => {
                let mut points = words.map(|word| {
                    let n: i64 = word
                        .split('/')
                        .next()
                        .unwrap_or("")
                        .parse()
                        .map_err(|_| INVALID)?;
                    let index = if n < 0 {
                        vertices.len() as i64 + n
                    } else {
                        n - 1
                    };
                    vertices.get(index as usize).copied().ok_or(INVALID)
                });
                let a = points.next().ok_or(INVALID)??;
                let mut b = points.next().ok_or(INVALID)??;
                let mut have_face = false;
                for c in points {
                    let c = c?;
                    out.push([a, b, c])?;
                    b = c;
                    have_face = true;
                }
                if !have_face {
                    return Err(INVALID.into());
                }
            }
            _ => {}
        }
    }
    out.finish(true)
}

#[derive(Default)]
struct Part {
    points: Vec<Vec3>,
    triangles: Vec<[usize; 3]>,
    links: Vec<Link>,
}

struct Link {
    model: String,
    id: u32,
    matrix: Mat4,
}

#[derive(Default)]
struct Model {
    objects: HashMap<u32, Part>,
    items: Vec<Link>,
}

#[derive(Default)]
struct Budget {
    faces: usize,
    points: usize,
    objects: usize,
    expanded: usize,
}

fn member_name(base: &str, raw: &str) -> Result<String> {
    if raw.is_empty() || raw.len() > 1024 || raw.contains([':', '\\', '\0']) {
        return Err(INVALID.into());
    }
    let mut parts = Vec::new();
    if !raw.starts_with('/') {
        parts.extend(base.split('/').filter(|s| !s.is_empty()));
        parts.pop();
    }
    for s in raw.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or(INVALID)?;
            }
            _ => parts.push(s),
        }
    }
    let name = parts.join("/").to_ascii_lowercase();
    if name.len() > 1024 {
        return Err(LIMIT.into());
    }
    Ok(name)
}

fn attribute(tag: &BytesStart<'_>, name: &[u8]) -> Result<Option<String>> {
    for (index, attr) in tag.attributes().enumerate() {
        if index >= 64 {
            return Err(LIMIT.into());
        }
        let attr = attr.map_err(|_| INVALID)?;
        if attr.key.local_name().as_ref() == name {
            if attr.value.len() > 4096 {
                return Err(LIMIT.into());
            }
            return Ok(Some(
                attr.unescape_value().map_err(|_| INVALID)?.into_owned(),
            ));
        }
    }
    Ok(None)
}

fn id(tag: &BytesStart<'_>, name: &[u8]) -> Result<u32> {
    attribute(tag, name)?
        .ok_or(INVALID)?
        .parse()
        .map_err(|_| INVALID.into())
}

fn transform(text: Option<&str>, unit: f32) -> Result<Mat4> {
    let Some(text) = text else {
        return Ok(Mat4::IDENTITY);
    };
    // 3MF stores row vectors and places the translation in the last row.
    // glam uses column vectors, so these triples become columns directly.
    let mut t = text.split_ascii_whitespace();
    let matrix = Mat4::from_cols(
        xyz(&mut t)?.extend(0.),
        xyz(&mut t)?.extend(0.),
        xyz(&mut t)?.extend(0.),
        (xyz(&mut t)? * unit).extend(1.),
    );
    if t.next().is_some() || !matrix.is_finite() {
        return Err(INVALID.into());
    }
    Ok(matrix)
}

fn triple<T: Copy + Default>(
    tag: &BytesStart<'_>,
    keys: [&[u8]; 3],
    read: impl Fn(&str) -> Result<T>,
) -> Result<[T; 3]> {
    let mut values = [T::default(); 3];
    let mut mask = 0;
    for (index, attr) in tag.attributes().enumerate() {
        if index >= 64 {
            return Err(LIMIT.into());
        }
        let attr = attr.map_err(|_| INVALID)?;
        if let Some(i) = keys.iter().position(|&k| k == attr.key.as_ref()) {
            values[i] = read(std::str::from_utf8(&attr.value).map_err(|_| INVALID)?)?;
            mask |= 1 << i;
            if mask == 7 {
                return Ok(values);
            }
        }
    }
    Err(INVALID.into())
}

fn parse_model(text: &str, name: &str, budget: &mut Budget) -> Result<Model> {
    let mut xml = Reader::from_str(text);
    let mut model = Model::default();
    let mut object = None;
    let mut unit = 1.;
    let mut depth = 0_u32;
    loop {
        let event = xml.read_event().map_err(|_| INVALID)?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Eof => break,
            Event::DocType(_) => return Err(INVALID.into()),
            Event::End(t) => {
                depth = depth.checked_sub(1).ok_or(INVALID)?;
                if t.local_name().as_ref() == b"object" {
                    object = None;
                }
            }
            Event::Start(tag) | Event::Empty(tag) => {
                if !empty {
                    depth += 1;
                }
                if depth > 64 || tag.len() > 32_768 {
                    return Err(LIMIT.into());
                }
                match tag.local_name().as_ref() {
                    b"model" => {
                        unit = match attribute(&tag, b"unit")?.as_deref() {
                            Some("micron") => 0.001,
                            Some("millimeter") | None => 1.,
                            Some("centimeter") => 10.,
                            Some("inch") => 25.4,
                            Some("foot") => 304.8,
                            Some("meter") => 1000.,
                            _ => return Err(INVALID.into()),
                        };
                    }
                    b"object" => {
                        budget.objects += 1;
                        if budget.objects > MAX_OBJECTS {
                            return Err(LIMIT.into());
                        }
                        let key = id(&tag, b"id")?;
                        if object.is_some() || model.objects.insert(key, Part::default()).is_some()
                        {
                            return Err(INVALID.into());
                        }
                        if !empty {
                            object = Some(key);
                        }
                    }
                    b"vertex" => {
                        budget.points += 1;
                        if budget.points > MAX_FACES * 2 {
                            return Err(LIMIT.into());
                        }
                        let coords = triple(&tag, [b"x", b"y", b"z"], number)?;
                        model
                            .objects
                            .get_mut(&object.ok_or(INVALID)?)
                            .ok_or(INVALID)?
                            .points
                            .push(Vec3::from_array(coords) * unit);
                    }
                    b"triangle" => {
                        budget.faces += 1;
                        if budget.faces > MAX_FACES {
                            return Err(LIMIT.into());
                        }
                        let indexes = triple(&tag, [b"v1", b"v2", b"v3"], |s| {
                            s.parse().map_err(|_| INVALID.into())
                        })?;
                        model
                            .objects
                            .get_mut(&object.ok_or(INVALID)?)
                            .ok_or(INVALID)?
                            .triangles
                            .push(indexes);
                    }
                    b"component" | b"item" => {
                        budget.objects += 1;
                        if budget.objects > MAX_OBJECTS {
                            return Err(LIMIT.into());
                        }
                        let link = Link {
                            model: match attribute(&tag, b"path")? {
                                Some(raw) => member_name(name, &raw)?,
                                None => name.to_owned(),
                            },
                            id: id(&tag, b"objectid")?,
                            matrix: transform(attribute(&tag, b"transform")?.as_deref(), unit)?,
                        };
                        if tag.local_name().as_ref() == b"item" {
                            model.items.push(link);
                        } else {
                            model
                                .objects
                                .get_mut(&object.ok_or(INVALID)?)
                                .ok_or(INVALID)?
                                .links
                                .push(link);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err(INVALID.into());
    }
    Ok(model)
}

fn expand(
    link: &Link,
    models: &HashMap<String, Model>,
    parent: Mat4,
    depth: usize,
    out: &mut Builder,
    budget: &mut Budget,
) -> Result<()> {
    budget.expanded += 1;
    if depth > 32 || budget.expanded > MAX_OBJECTS {
        return Err("3MF contains too many components or a circular reference.".into());
    }
    let part = models
        .get(&link.model)
        .and_then(|m| m.objects.get(&link.id))
        .ok_or(INVALID)?;
    let matrix = parent * link.matrix;
    if !matrix.is_finite() {
        return Err(INVALID.into());
    }
    let point = |i: usize| {
        part.points
            .get(i)
            .map(|v| matrix.transform_point3(*v))
            .ok_or(INVALID)
    };
    for &[a, b, c] in &part.triangles {
        out.push([point(a)?, point(b)?, point(c)?])?;
    }
    for child in &part.links {
        expand(child, models, matrix, depth + 1, out, budget)?;
    }
    Ok(())
}

fn primary_model(rels: &str) -> Result<Option<String>> {
    let mut xml = Reader::from_str(rels);
    loop {
        match xml.read_event().map_err(|_| INVALID)? {
            Event::Eof => return Ok(None),
            Event::DocType(_) => return Err(INVALID.into()),
            Event::Start(t) | Event::Empty(t)
                if t.local_name().as_ref() == b"Relationship"
                    && attribute(&t, b"Type")?.is_some_and(|s| s.ends_with("/3dmodel")) =>
            {
                if attribute(&t, b"TargetMode")?.is_some_and(|s| s.eq_ignore_ascii_case("External"))
                {
                    return Err(INVALID.into());
                }
                return Ok(Some(member_name(
                    "",
                    &attribute(&t, b"Target")?.ok_or(INVALID)?,
                )?));
            }
            _ => {}
        }
    }
}

fn package(data: &[u8], mut remaining: u64) -> Result<Mesh> {
    // Bound ZIP directory allocation before the archive parser sees a count.
    let trailer = &data[data.len().saturating_sub(65557 + 20)..];
    let pos = trailer
        .windows(4)
        .rposition(|s| s == b"PK\x05\x06")
        .ok_or(INVALID)?;
    let end = trailer.get(pos..pos + 22).ok_or(INVALID)?;
    if pos + 22 + usize::from(u16::from_le_bytes([end[20], end[21]])) != trailer.len()
        || (pos >= 20 && trailer[pos - 20..].starts_with(b"PK\x06\x07"))
        || end[4..8] != [0; 4]
        || end[8..10] != end[10..12]
        || u16::from_le_bytes([end[10], end[11]]) > 8192
        || u32::from_le_bytes(end[12..16].try_into().unwrap()) > 8 * 1024 * 1024
    {
        return Err(LIMIT.into());
    }
    let mut archive = ZipArchive::new(Cursor::new(data)).map_err(|_| INVALID)?;
    if archive.len() > 8192 {
        return Err(LIMIT.into());
    }
    let mut names = HashMap::new();
    for (i, name) in archive.file_names().enumerate() {
        let name = name.map_err(|_| INVALID)?;
        if name.ends_with('/') {
            continue;
        }
        if names.insert(member_name("", &name)?, i).is_some() {
            return Err(INVALID.into());
        }
    }
    let mut read = |path: &str| -> Result<String> {
        let i = *names.get(path).ok_or("The 3MF model part is missing.")?;
        let file = archive.by_index(i).map_err(|_| INVALID)?;
        if !file.is_file()
            || file.is_symlink()
            || file.encrypted()
            || file.size() > remaining
            || (path == "_rels/.rels" && file.size() > 1024 * 1024)
        {
            return Err(LIMIT.into());
        }
        let expected = file.size();
        let mut text = String::with_capacity(expected as usize);
        file.take(expected + 1)
            .read_to_string(&mut text)
            .map_err(|_| INVALID)?;
        if text.len() as u64 != expected {
            return Err(INVALID.into());
        }
        remaining = remaining.checked_sub(text.len() as u64).ok_or(LIMIT)?;
        Ok(text)
    };
    let mut root = "3d/3dmodel.model".to_owned();
    if names.contains_key("_rels/.rels") {
        if let Some(target) = primary_model(&read("_rels/.rels")?)? {
            root = target;
        }
    }
    let mut pending = vec![root.clone()];
    let mut models = HashMap::new();
    let mut budget = Budget::default();
    while let Some(name) = pending.pop() {
        if models.contains_key(&name) {
            continue;
        }
        if !name.ends_with(".model") || models.len() >= 1024 {
            return Err(LIMIT.into());
        }
        let model = parse_model(&read(&name)?, &name, &mut budget)?;
        for link in model
            .items
            .iter()
            .chain(model.objects.values().flat_map(|p| &p.links))
        {
            if link.model != name {
                pending.push(link.model.clone());
            }
        }
        models.insert(name, model);
    }
    let mut out = Builder::default();
    for link in &models[&root].items {
        expand(link, &models, Mat4::IDENTITY, 0, &mut out, &mut budget)?;
    }
    out.finish(false)
}

#[derive(Clone, Copy, PartialEq)]
struct Camera {
    yaw: f32,
    tilt: f32,
    zoom: f32,
    pan: egui::Vec2,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: -0.60,
            tilt: -0.95,
            zoom: 1.,
            pan: egui::Vec2::ZERO,
        }
    }
}

impl Camera {
    fn rotation(self) -> Quat {
        Quat::from_rotation_x(self.tilt) * Quat::from_rotation_z(self.yaw)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Frame {
    camera: Camera,
    size: [usize; 2],
}

fn material(mut n: Vec3) -> egui::Color32 {
    // Keep open and inverted surfaces visible. Cool key, soft overhead fill,
    // a white satin highlight and a grazing edge accent.
    if n.z < 0. {
        n = -n;
    }
    let key = n.dot(Vec3::new(-0.48, 0.73, 0.486)).max(0.);
    let fill = (0.5 + 0.5 * n.y).clamp(0., 1.);
    let light = 0.24 + 0.54 * key + 0.25 * fill;
    let highlight = n.dot(Vec3::new(-0.28, 0.42, 0.863)).max(0.).powi(24);
    let rim = (1. - n.z).clamp(0., 1.).powi(3);
    let rgb = Vec3::new(28., 35., 44.)
        + Vec3::new(140., 148., 156.) * light
        + Vec3::new(60., 65., 70.) * highlight
        + Vec3::new(29., 35., 45.) * rim;
    egui::Color32::from_rgb(rgb.x as u8, rgb.y as u8, rgb.z as u8)
}

// Rasterise off the UI thread. Scanlines bound the work even for thin
// diagonal triangles. A depth buffer handles crossing surfaces and holes.
fn render(faces: &[Face], frame: Frame, stop: &AtomicBool) -> Result<egui::ColorImage> {
    let [w, h] = frame.size;
    let mut pixels = vec![egui::Color32::TRANSPARENT; w * h];
    let mut z = vec![f32::NEG_INFINITY; w * h];
    let rot = glam::Mat3::from_quat(frame.camera.rotation());
    let scale = 0.48 * w.min(h) as f32 * frame.camera.zoom;
    let centre = Vec3::new(
        w as f32 * (0.5 + frame.camera.pan.x),
        h as f32 * (0.5 + frame.camera.pan.y),
        0.,
    );
    let project = |v| (rot * v) * Vec3::new(scale, -scale, scale) + centre;
    let mut work = 120_000_000usize;
    for (i, face) in faces.iter().enumerate() {
        if i % 256 == 0 && stop.load(Ordering::Relaxed) {
            return Err("Preview closed.".into());
        }
        let [mut a, mut b, mut c] = face.p.map(project);
        if a.y > b.y {
            std::mem::swap(&mut a, &mut b);
        }
        if a.y > c.y {
            std::mem::swap(&mut a, &mut c);
        }
        if b.y > c.y {
            std::mem::swap(&mut b, &mut c);
        }
        let top = (a.y - 0.5).ceil() as usize;
        let bottom = ((c.y - 0.5).ceil() as usize).min(h);
        if top >= bottom {
            continue;
        }
        work = work.checked_sub(bottom - top).ok_or(LIMIT)?;
        let colour = material(rot * face.normal);
        let long = (c - a) / (c.y - a.y);
        for row in top..bottom {
            let y = row as f32 + 0.5;
            let (p, q) = if y < b.y { (a, b) } else { (b, c) };
            if q.y <= p.y {
                continue;
            }
            let mut left = a + long * (y - a.y);
            let mut right = p + (q - p) * ((y - p.y) / (q.y - p.y));
            if left.x > right.x {
                std::mem::swap(&mut left, &mut right);
            }
            let first = (left.x - 0.5).ceil() as usize;
            let end = ((right.x - 0.5).ceil() as usize).min(w);
            if first >= end {
                continue;
            }
            work = work.checked_sub(end - first).ok_or(LIMIT)?;
            let dz = (right.z - left.z) / (right.x - left.x);
            let mut depth = left.z + (first as f32 + 0.5 - left.x) * dz;
            for k in row * w + first..row * w + end {
                if depth > z[k] {
                    z[k] = depth;
                    pixels[k] = colour;
                }
                depth += dz;
            }
        }
    }
    // A short contact shadow around recesses helps read small mechanical features.
    if w > 10 && h > 10 {
        for y in 4..h - 4 {
            for x in 4..w - 4 {
                let i = y * w + x;
                if z[i].is_finite() {
                    let mut neighbours = 0;
                    for j in [i - 4, i + 4, i - 4 * w, i + 4 * w] {
                        if z[j] - z[i] > 5. {
                            neighbours += 1;
                        }
                    }
                    if neighbours > 0 {
                        let col = pixels[i];
                        let darken =
                            |v: u8| (f32::from(v) * (1. - neighbours as f32 * 0.075)) as u8;
                        pixels[i] = egui::Color32::from_rgb(
                            darken(col.r()),
                            darken(col.g()),
                            darken(col.b()),
                        );
                    }
                }
            }
        }
    }
    Ok(egui::ColorImage::new([w, h], pixels))
}

struct InFlight {
    frame: Frame,
    cancel: Arc<AtomicBool>,
    job: JoinHandle<Result<egui::ColorImage>>,
}

#[derive(Default)]
pub struct View {
    camera: Camera,
    model: std::sync::Weak<Vec<Face>>,
    texture: Option<egui::TextureHandle>,
    rendered: Option<Frame>,
    pending: Option<InFlight>,
    error: Option<String>,
}

impl Drop for View {
    fn drop(&mut self) {
        if let Some(task) = &self.pending {
            task.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl View {
    fn store(&mut self, ctx: &egui::Context, mesh: &Mesh, frame: Frame, image: egui::ColorImage) {
        if frame.camera == Camera::default()
            && mesh.default_frame.get().is_none()
            && image.pixels.len() <= MAX_CACHED_PIXELS
        {
            mesh.default_frame.get_or_init(|| {
                (
                    frame,
                    ctx.load_texture("model", image, egui::TextureOptions::LINEAR),
                )
            });
            self.texture = None;
        } else if let Some(texture) = self.texture.as_mut() {
            texture.set(image, egui::TextureOptions::LINEAR);
        } else {
            self.texture = Some(ctx.load_texture("model", image, egui::TextureOptions::LINEAR));
        }
    }

    fn texture_id(&self, mesh: &Mesh) -> Option<egui::TextureId> {
        self.texture
            .as_ref()
            .map(|t| t.id())
            .or_else(|| self.rendered.and_then(|f| mesh.saved_texture(f)))
    }

    // One frame in flight. Intermediate camera motion is coalesced, never queued.
    fn update(&mut self, ctx: &egui::Context, mesh: &Mesh, frame: Frame) {
        if mesh.saved_texture(frame).is_some() {
            if let Some(task) = self.pending.take() {
                task.cancel.store(true, Ordering::Relaxed);
            }
            self.rendered = Some(frame);
            self.texture = None;
            self.error = None;
            return;
        }
        if self.pending.as_ref().is_some_and(|f| f.job.is_finished()) {
            let done = self.pending.take().unwrap();
            self.rendered = Some(done.frame);
            match done.job.join().unwrap_or_else(|_| Err(INVALID.into())) {
                Ok(image) => {
                    self.error = None;
                    self.store(ctx, mesh, done.frame, image);
                }
                Err(e) => self.error = Some(e),
            }
        }
        if self.pending.is_none() && self.rendered != Some(frame) {
            let faces = mesh.faces.clone();
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = cancel.clone();
            let gui = ctx.clone();
            let result = std::thread::Builder::new()
                .name("model preview".into())
                .spawn(move || {
                    let image = render(&faces, frame, &stop);
                    gui.request_repaint();
                    image
                });
            match result {
                Ok(job) => self.pending = Some(InFlight { frame, cancel, job }),
                Err(e) => {
                    self.rendered = Some(frame);
                    self.error = Some(e.to_string());
                }
            }
        }
        if self.pending.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(20));
        }
    }
}

pub fn show(ui: &mut egui::Ui, mesh: &Mesh, view: &mut View) {
    use egui::{pos2, vec2, Align2, Color32, FontId, PointerButton, Rect};
    let id = Arc::downgrade(&mesh.faces);
    if !view.model.ptr_eq(&id) {
        *view = View::default();
        view.model = id;
    }
    let size = ui.available_size();
    if size.x < 12. || size.y < 12. || !size.is_finite() {
        return;
    }
    let (bounds, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let footer = if size.y > 150. { 47. } else { 0. };
    let rect = Rect::from_min_max(bounds.min, bounds.max - vec2(0., footer));
    let response = ui.interact(rect, ui.id().with("orbit"), egui::Sense::click_and_drag());
    let d = response.drag_delta();
    if response.dragged_by(PointerButton::Primary) {
        view.camera.yaw += d.x * 0.012;
        view.camera.tilt += d.y * 0.012;
    } else if response.dragged() {
        let limit = egui::Vec2::splat(0.48 * view.camera.zoom + 0.48);
        view.camera.pan = (view.camera.pan + d / rect.size()).clamp(-limit, limit);
    }
    if response.hovered() {
        let zoom = ui.input(|i| (i.raw_scroll_delta.y * 0.0035).exp() * i.zoom_delta());
        if zoom != 1. {
            let before = view.camera.zoom;
            view.camera.zoom = (before * zoom).clamp(0.2, 64.);
            if let Some(mouse) = response.hover_pos() {
                let focus = (mouse - rect.center()) / rect.size();
                view.camera.pan = focus + (view.camera.pan - focus) * (view.camera.zoom / before);
            }
        }
        ui.ctx().set_cursor_icon(if response.dragged() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        });
    }
    if response.double_clicked() {
        view.camera = Camera::default();
    }
    let painter = ui.painter_at(bounds);
    let muted = ui.visuals().weak_text_color();
    if footer > 0. {
        let y = rect.bottom() + 7.;
        let box_at = |right: f32, width: f32| {
            Rect::from_min_size(pos2(bounds.right() - right, y), vec2(width, 25.))
        };
        if size.x >= 100. && ui.put(box_at(47., 45.), egui::Button::new("Fit")).clicked() {
            view.camera = Camera::default();
        }
        if size.x >= 380. {
            if ui.put(box_at(98., 46.), egui::Button::new("Top")).clicked() {
                view.camera = Camera {
                    yaw: 0.,
                    tilt: 0.,
                    ..Camera::default()
                };
            }
            if ui
                .put(box_at(157., 54.), egui::Button::new("Front"))
                .clicked()
            {
                view.camera = Camera {
                    yaw: 0.,
                    tilt: -std::f32::consts::FRAC_PI_2,
                    ..Camera::default()
                };
            }
        }
        let mut reserved = if size.x >= 380. { 160. } else { 50. };
        if size.x >= 450. {
            let half_pi = std::f32::consts::FRAC_PI_2;
            for (min_width, label, yaw, tilt) in [
                (450., "Right", -half_pi, -half_pi),
                (540., "Left", half_pi, -half_pi),
                (610., "Rear", std::f32::consts::PI, -half_pi),
                (685., "Bottom", 0., std::f32::consts::PI),
            ] {
                if size.x < min_width {
                    break;
                }
                let width = if label == "Bottom" { 68. } else { 54. };
                reserved += width + 5.;
                if ui
                    .put(box_at(reserved - 3., width), egui::Button::new(label))
                    .clicked()
                {
                    view.camera = Camera {
                        yaw,
                        tilt,
                        ..Camera::default()
                    };
                }
            }
        }
        let text = painter.with_clip_rect(Rect::from_min_max(
            bounds.min,
            bounds.max - vec2(reserved, 0.),
        ));
        let Vec3 { x, y: dim_y, z } = mesh.dimensions;
        text.text(
            pos2(bounds.left() + 3., y),
            Align2::LEFT_TOP,
            format!("{x:.2} × {dim_y:.2} × {z:.2} {}", mesh.units),
            FontId::proportional(12.),
            ui.visuals().text_color(),
        );
        let mut details = format!("{} triangles", mesh.faces.len());
        if size.x - reserved >= 270. {
            details.push_str("   ·   Drag to orbit, scroll to zoom");
        }
        text.text(
            pos2(bounds.left() + 3., y + 17.),
            Align2::LEFT_TOP,
            details,
            FontId::proportional(11.),
            muted,
        );
    }
    let dark = ui.visuals().dark_mode;
    let bg = if dark {
        Color32::from_rgb(32, 32, 32)
    } else {
        Color32::from_rgb(248, 249, 251)
    };
    painter.rect_filled(rect, 7., bg);
    let queued = mesh
        .geometry
        .as_ref()
        .is_some_and(|g| gpu::queue(&painter, rect, g, view.camera));
    if !queued {
        show_software(ui, mesh, view, &painter, rect, muted);
    }
    if rect.size().min_elem() >= 155. {
        let centre = rect.left_bottom() + vec2(33., -33.);
        for (axis, label, colour) in [
            (Vec3::X, "X", Color32::from_rgb(213, 87, 89)),
            (Vec3::Y, "Y", Color32::from_rgb(45, 164, 110)),
            (Vec3::Z, "Z", Color32::from_rgb(67, 141, 218)),
        ] {
            let screen = view.camera.rotation() * axis;
            let dir = vec2(screen.x, -screen.y);
            if dir.length() > 0.15 {
                painter.line_segment([centre, centre + 17. * dir], (1.7, colour));
                painter.text(
                    centre + 24. * dir,
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(10.),
                    colour,
                );
            }
        }
    }
}

fn show_software(
    ui: &egui::Ui,
    mesh: &Mesh,
    view: &mut View,
    painter: &egui::Painter,
    rect: egui::Rect,
    muted: egui::Color32,
) {
    use egui::{pos2, vec2, Align2, Color32, FontId, Rect};
    let cap = (8_388_608.0_f32 / rect.area().max(1.)).sqrt();
    let factor = (ui.ctx().pixels_per_point() * 1.5)
        .min(cap)
        .min(4096. / rect.size().max_elem());
    let size = (rect.size() * factor).round().max(vec2(1., 1.));
    let frame = Frame {
        camera: view.camera,
        size: [size.x as usize, size.y as usize],
    };
    view.update(ui.ctx(), mesh, frame);
    if let Some(e) = &view.error {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            e,
            FontId::proportional(12.),
            muted,
        );
    } else if let Some(texture) = view.texture_id(mesh) {
        painter.image(
            texture,
            rect,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
    } else {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Rendering model…",
            FontId::proportional(13.),
            muted,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn default_pose_reuses_texture_and_mesh_eviction_frees_it() {
        let ctx = egui::Context::default();
        let mesh = obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3").unwrap();
        let mut first = View::default();
        let frame = Frame {
            camera: Camera::default(),
            size: [120, 128],
        };
        let raster = || egui::ColorImage::filled(frame.size, egui::Color32::GREEN);
        first.store(&ctx, &mesh, frame, raster());
        let original = mesh.saved_texture(frame).unwrap();
        assert!(mesh
            .saved_texture(Frame {
                size: [124, 128],
                ..frame
            })
            .is_none());
        let mut second = View::default();
        second.update(&ctx, &mesh, frame);
        assert_eq!(second.texture_id(&mesh), Some(original));
        assert!(second.pending.is_none());
        let mut rotated = frame;
        rotated.camera.yaw += 1.;
        second.store(&ctx, &mesh, rotated, raster());
        assert_ne!(second.texture_id(&mesh), Some(original));
        assert!(mesh.saved_texture(rotated).is_none());
        second.update(&ctx, &mesh, frame);
        assert_eq!(second.texture_id(&mesh), Some(original));
        drop(mesh);
        assert!(ctx.tex_manager().read().meta(original).is_none());
    }

    #[test]
    fn oversize_default_render_remains_transient() {
        let ctx = egui::Context::default();
        let mesh = obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3").unwrap();
        let frame = Frame {
            camera: Camera::default(),
            size: [1281, 1280],
        };
        let mut view = View::default();
        view.store(
            &ctx,
            &mesh,
            frame,
            egui::ColorImage::filled(frame.size, egui::Color32::WHITE),
        );
        assert!(view.texture.is_some());
        assert!(mesh.default_frame.get().is_none());
        assert!(mesh.bytes() > MAX_CACHED_PIXELS * 4);
    }

    fn zip_bytes(members: &[(&str, &str)]) -> Vec<u8> {
        let mut write = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in members {
            write
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            write.write_all(text.as_bytes()).unwrap();
        }
        write.finish().unwrap().into_inner()
    }

    #[test]
    fn stl_binary_solid_header_and_ascii() {
        let mut data = vec![0; 84];
        data[0..5].copy_from_slice(b"solid");
        data[80] = 1;
        for p in [Vec3::ZERO, Vec3::ZERO, Vec3::X, 3. * Vec3::Y] {
            for f in p.to_array() {
                data.extend(f.to_le_bytes());
            }
        }
        data.extend([0, 0]);
        let m = stl(&data).unwrap();
        assert_eq!(m.dimensions, Vec3::new(1., 3., 0.));
        assert_eq!(
            stl(b"solid abc\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 3 0\nendsolid")
                .unwrap()
                .dimensions,
            m.dimensions
        );
        assert!(stl(&data[..data.len() - 1]).is_err());
        data[96..100].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(stl(&data).is_err());
    }

    #[test]
    fn obj_relative_indices_and_face_texture_references() {
        let m = obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf -4/1 -3//3 -2 -1 # quad").unwrap();
        assert_eq!(m.dimensions, Vec3::new(1., 1., 0.));
        assert_eq!(m.faces.len(), 2);
        assert!(obj(b"v 1 0 0\nf 1 2 3").is_err());
        assert!(obj(b"v NaN 0 1").is_err());
    }

    #[test]
    fn package_nested_rotation_and_cross_file_units() {
        let rels = r#"<Relationships><Relationship Type="3mf/3dmodel" Target="/3D/main.model"/></Relationships>"#;
        let assembly = r#"<model xmlns:p="3mf" unit="centimeter"><resources>
        <object id="1"><components><component p:path="/3D/Objects/part.model" objectid="2" transform="1 0 0 0 1 0 0 0 1 1 0 0"/></components></object>
        </resources><build><item objectid="1" transform="0 1 0 -1 0 0 0 0 1 0 0 0"/>
        <item objectid="1"/></build></model>"#;
        let part = r#"<model unit="inch"><resources>
        <object id="2"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="2" z="0"/></vertices>
        <triangles><triangle v2="1" v3="2" v1="0"/></triangles></mesh></object>
        </resources></model>"#;
        let data = zip_bytes(&[
            ("_rels/.rels", rels),
            ("3D/main.model", assembly),
            ("3D/Objects/part.model", part),
        ]);
        let m = package(&data, MAX_XML).unwrap();
        assert!(package(&data, 128).is_err());
        assert_eq!(m.faces.len(), 2);
        assert!(m.dimensions.abs_diff_eq(Vec3::new(86.2, 50.8, 0.), 1e-4));
    }

    #[test]
    fn package_guards_references_units_and_transforms() {
        let cyclic = r#"<model><resources><object id="1"><components>
        <component objectid="1"/></components></object></resources><build><item objectid="1"/></build></model>"#;
        let data = zip_bytes(&[("3D/3dmodel.model", cyclic)]);
        assert!(package(&data, MAX_XML).is_err());
        assert!(transform(Some("0 1 2"), 1.).is_err());
        assert!(member_name("3D/model.model", "../../outside").is_err());
        assert!(member_name("3D/model.model", "https://example.invalid/foo").is_err());
        assert_eq!(
            member_name("3D/model.model", "Objects/foo.model").unwrap(),
            "3d/objects/foo.model"
        );
        assert!(parse_model(
            r#"<model unit="nonsense"/>"#,
            "file",
            &mut Budget::default()
        )
        .is_err());
        assert!(parse_model("<!DOCTYPE model><model/>", "file", &mut Budget::default()).is_err());
    }

    #[test]
    fn depth_resolves_overlapping_triangles_independently_of_order() {
        let frame = Frame {
            camera: Camera {
                yaw: 0.,
                tilt: 0.,
                ..Camera::default()
            },
            size: [128, 128],
        };
        let mut faces = [
            Face {
                p: [
                    Vec3::new(-0.9, -0.9, 0.1),
                    Vec3::new(0.9, -0.9, 0.1),
                    Vec3::new(0., 0.9, 0.1),
                ],
                normal: Vec3::Z,
            },
            Face {
                p: [
                    Vec3::new(-0.9, -0.9, -0.9),
                    Vec3::new(0.9, -0.9, -0.9),
                    Vec3::new(0., 0.9, -0.6),
                ],
                normal: Vec3::Y,
            },
        ];
        let stop = AtomicBool::new(false);
        let a = render(&faces, frame, &stop).unwrap();
        faces.reverse();
        let b = render(&faces, frame, &stop).unwrap();
        assert_eq!(a.pixels, b.pixels);
        assert_eq!(a.pixels[64 * 128 + 64], material(Vec3::Z));
        assert_eq!(a.pixels[0], egui::Color32::TRANSPARENT);
        stop.store(true, Ordering::Relaxed);
        assert!(render(&faces, frame, &stop).is_err());
    }
}

#[test]
fn thumbnail_coverage_does_not_add_a_black_fringe() {
    use egui::Color32;
    let fg = Color32::from_rgb(120, 150, 170);
    let bg = Color32::TRANSPARENT;
    assert_eq!(resolve_thumbnail(&[fg, bg, bg, bg], 1), [120, 150, 170, 64]);
    assert_eq!(resolve_thumbnail(&[fg; 4], 1), [120, 150, 170, 255]);
    assert_eq!(resolve_thumbnail(&[bg; 4], 1), [0, 0, 0, 0]);
}
