//! Read only decoders for use on background workers. Nothing is extracted to
//! disk, opened in another application, or loaded through a web view.
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use quick_xml::{events::Event, Reader};
use std::{
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom},
    os::windows::fs::MetadataExt,
    path::{Component, Path, Prefix},
};
use windows::{
    core::{HSTRING, PCWSTR},
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapInterpolationMode, BitmapPixelFormat,
        BitmapTransform, ColorManagementMode, ExifOrientationMode,
    },
    Storage::{
        FileProperties::{ThumbnailMode, ThumbnailOptions, ThumbnailType},
        StorageFile,
        Streams::InMemoryRandomAccessStream,
    },
    Win32::{
        Storage::FileSystem::{
            GetDriveTypeW, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            FILE_ATTRIBUTE_RECALL_ON_OPEN,
        },
        System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    },
};
use zip::ZipArchive;

pub enum Preview {
    Raster {
        width: usize,
        height: usize,
        rgba: Vec<u8>,
        pages: usize,
    },
    Text(String),
    Unsupported,
}

type Result<T> = std::result::Result<T, String>;
const MIB: u64 = 1 << 20;
const TEXT_LIMIT: usize = 64 * 1024;
const MAX_EDGE: u32 = 4096;
const MAX_PIXELS: u64 = 50_000_000;
const MAX_XML: u64 = 4 * MIB;

fn message(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

pub fn is_local(path: &Path) -> bool {
    let Ok(absolute) = std::path::absolute(path) else {
        return false;
    };
    let Some(Component::Prefix(p)) = absolute.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = p.kind() else {
        return false;
    };
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    // Removable, fixed, optical and RAM disks. A drive letter alone may be a
    // mapped share. Do this before even asking for the file's metadata.
    matches!(
        unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) },
        2 | 3 | 5 | 6
    )
}

fn check_file(path: &Path) -> Result<u64> {
    if !is_local(path) {
        return Err("Automatic previews are disabled for network and device paths.".into());
    }
    let meta = fs::symlink_metadata(path).map_err(message)?;
    if !meta.is_file() || meta.is_symlink() {
        return Err("Select a local file to preview.".into());
    }
    let offline = FILE_ATTRIBUTE_OFFLINE.0
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
        | FILE_ATTRIBUTE_RECALL_ON_OPEN.0;
    if meta.file_attributes() & offline != 0 {
        return Err("Save this cloud file locally to preview it.".into());
    }
    Ok(meta.len())
}

fn image_format(ext: &str) -> bool {
    matches!(
        ext,
        "png"
            | "jpg"
            | "jpeg"
            | "jpe"
            | "jfif"
            | "bmp"
            | "tif"
            | "tiff"
            | "webp"
            | "gif"
            | "ico"
            | "tga"
            | "pnm"
            | "pbm"
            | "pgm"
            | "ppm"
            | "pam"
            | "heic"
            | "heif"
            | "avif"
            | "jxr"
            | "jxl"
            | "dng"
            | "cr2"
            | "cr3"
            | "nef"
            | "arw"
            | "rw2"
            | "raf"
            | "orf"
            | "pef"
            | "raw"
    )
}

fn media_format(ext: &str) -> bool {
    matches!(
        ext,
        "mp4"
            | "avi"
            | "m4v"
            | "mov"
            | "mkv"
            | "webm"
            | "wmv"
            | "mpeg"
            | "mpg"
            | "3gp"
            | "m2ts"
            | "mp3"
            | "aac"
            | "m4a"
            | "flac"
            | "ogg"
            | "wav"
            | "wma"
    )
}

pub fn load(path: &Path, page: usize, max_edge: u32) -> Result<Preview> {
    let edge = max_edge.clamp(1, MAX_EDGE);
    let size = check_file(path)?;
    let ext = extension(path);
    match ext.as_str() {
        "pdf" if size <= 512 * MIB => pdf(path, page, edge),
        "pdf" => Err("PDF exceeds the 512 MiB preview limit.".into()),
        "svg" if size <= 2 * MIB => svg(path, edge),
        "svg" => Err("SVG exceeds the 2 MiB preview limit.".into()),
        e if image_format(e) && size <= 128 * MIB => {
            // WIC can downsample during JPEG decoding and handle installed
            // camera codecs. Rust covers WebP, TGA and portable pixmaps too.
            windows_image(path, edge)
                .or_else(|_| rust_image(path, edge))
                .or_else(|error| shell_thumbnail(path, edge, true).ok_or(error))
        }
        e if image_format(e) => Err("Image exceeds the 128 MiB preview limit.".into()),
        e if media_format(e) => {
            Ok(shell_thumbnail(path, edge, false).unwrap_or(Preview::Unsupported))
        }
        "docx" | "docm" | "dotx" | "xlsx" | "xlsm" | "pptx" | "pptm" | "odt" | "ods" | "odp"
        | "zip" | "epub" | "jar" | "apk" | "cbz" | "whl" => archive(path, &ext, size),
        "exe" | "com" | "dll" | "lnk" | "msi" | "sys" | "url" | "scr" | "pif" | "regtrans-ms"
        | "iso" | "vhd" | "vhdx" => Ok(Preview::Unsupported),
        _ => text(path),
    }
}

pub fn thumbnail(path: &Path, max_edge: u32) -> Option<Preview> {
    let ext = extension(path);
    let edge = max_edge.clamp(1, 512);
    let size = check_file(path).ok()?;
    match ext.as_str() {
        "3mf" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" => {
            embedded_thumbnail(path, size, edge).or_else(|| shell_thumbnail(path, edge, true))
        }
        "svg" if size <= 2 * MIB => svg(path, edge).ok(),
        "pdf" if size <= 64 * MIB => {
            shell_thumbnail(path, edge, true).or_else(|| pdf(path, 0, edge).ok())
        }
        e if image_format(e) && size <= 128 * MIB => shell_thumbnail(path, edge, true)
            .or_else(|| windows_image(path, edge).ok())
            .or_else(|| rust_image(path, edge).ok()),
        e if media_format(e) => shell_thumbnail(path, edge, false),
        _ => None,
    }
}

// Balance exactly one successful RoInitialize on each worker. Keep the
// apartment between requests, but never hold open a document between reads.
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}
thread_local! {
    static APARTMENT: Result<Apartment> = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
        .map(|_| Apartment).map_err(message);
}

fn storage_file(path: &Path) -> Result<StorageFile> {
    APARTMENT.with(|apt| apt.as_ref().map(|_| ()).map_err(Clone::clone))?;
    let absolute = std::path::absolute(path).map_err(message)?;
    let name = HSTRING::from(absolute.as_path());
    StorageFile::GetFileFromPathAsync(&name)
        .and_then(|op| op.join())
        .map_err(message)
}

fn check_dimensions(w: u32, h: u32) -> Result<()> {
    if w == 0 || h == 0 || w.max(h) > 32_768 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err("Image dimensions exceed the preview limit.".into());
    }
    Ok(())
}

fn fit(width: f32, height: f32, edge: u32) -> (u32, u32) {
    let scale = edge as f32 / width.max(height);
    (
        (width * scale).round().max(1.0) as u32,
        (height * scale).round().max(1.0) as u32,
    )
}

fn decode(decoder: BitmapDecoder, edge: u32, pages: usize) -> Result<Preview> {
    let w = decoder.PixelWidth().map_err(message)?;
    let h = decoder.PixelHeight().map_err(message)?;
    check_dimensions(w, h)?;
    let (mut width, mut height) = fit(w as f32, h as f32, edge.min(w.max(h)));
    let transform = BitmapTransform::new().map_err(message)?;
    transform.SetScaledWidth(width).map_err(message)?;
    transform.SetScaledHeight(height).map_err(message)?;
    transform
        .SetInterpolationMode(BitmapInterpolationMode::Linear)
        .map_err(message)?;
    // WinRT scales the raw frame before applying EXIF rotation.
    if decoder.OrientedPixelWidth().map_err(message)? != w {
        std::mem::swap(&mut width, &mut height);
    }
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        )
        .and_then(|op| op.join())
        .and_then(|p| p.DetachPixelData())
        .map_err(message)?;
    if pixels.len() != width as usize * height as usize * 4 {
        return Err("The image decoder returned an incomplete frame.".into());
    }
    Ok(Preview::Raster {
        width: width as usize,
        height: height as usize,
        rgba: pixels.to_vec(),
        pages,
    })
}

fn windows_image(path: &Path, edge: u32) -> Result<Preview> {
    let stream = storage_file(path)?
        .OpenReadAsync()
        .and_then(|op| op.join())
        .map_err(message)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)
        .and_then(|op| op.join())
        .map_err(message)?;
    decode(decoder, edge, 1)
}

fn shell_thumbnail(path: &Path, edge: u32, cache_only: bool) -> Option<Preview> {
    let options = if cache_only {
        ThumbnailOptions::ReturnOnlyIfCached
    } else {
        ThumbnailOptions::None
    };
    let stream = storage_file(path)
        .ok()?
        .GetThumbnailAsync(ThumbnailMode::SingleItem, edge.min(1024), options)
        .ok()?
        .join()
        .ok()?;
    if stream.Type().ok()? != ThumbnailType::Image {
        return None;
    }
    let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.join().ok()?;
    decode(decoder, edge, 1).ok()
}

fn pdf(path: &Path, page: usize, edge: u32) -> Result<Preview> {
    let file = storage_file(path)?;
    let doc = PdfDocument::LoadFromFileAsync(&file)
        .and_then(|op| op.join())
        .map_err(|e| format!("Cannot open this PDF. {e}"))?;
    let pages = doc.PageCount().map_err(message)? as usize;
    if page >= pages {
        return Err("This PDF page is unavailable.".into());
    }
    let frame = doc.GetPage(page as u32).map_err(message)?;
    let size = frame.Size().map_err(message)?;
    if !size.Width.is_finite()
        || !size.Height.is_finite()
        || size.Width <= 0.0
        || size.Height <= 0.0
    {
        return Err("Invalid PDF page size.".into());
    }
    let (width, height) = fit(size.Width, size.Height, edge);
    let options = PdfPageRenderOptions::new().map_err(message)?;
    options.SetDestinationWidth(width).map_err(message)?;
    options.SetDestinationHeight(height).map_err(message)?;
    // An uncompressed in-memory bitmap avoids a PNG encoding round trip.
    options
        .SetBitmapEncoderId(BitmapEncoder::BmpEncoderId().map_err(message)?)
        .map_err(message)?;
    let stream = InMemoryRandomAccessStream::new().map_err(message)?;
    let rendered = frame
        .RenderWithOptionsToStreamAsync(&stream, &options)
        .and_then(|op| op.join());
    let _ = frame.Close();
    rendered.map_err(message)?;
    stream.Seek(0).map_err(message)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)
        .and_then(|op| op.join())
        .map_err(message)?;
    decode(decoder, edge, pages)
}

fn rust_image(path: &Path, edge: u32) -> Result<Preview> {
    let reader = ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(message)?;
    decode_image(reader, edge, MAX_PIXELS)
}

fn decode_image<R: std::io::BufRead + Seek>(
    mut reader: ImageReader<R>,
    edge: u32,
    max_pixels: u64,
) -> Result<Preview> {
    let mut limits = Limits::default();
    let max_bytes = (192 * MIB).min(max_pixels * 4);
    limits.max_alloc = Some(max_bytes);
    limits.max_image_width = Some(32_768);
    limits.max_image_height = Some(32_768);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(message)?;
    let (w, h) = decoder.dimensions();
    check_dimensions(w, h)?;
    if decoder.total_bytes() > max_bytes || u64::from(w) * u64::from(h) > max_pixels {
        return Err("The decoded image exceeds the preview limit.".into());
    }
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(message)?;
    if w.max(h) > edge {
        img = img.thumbnail(edge, edge);
    }
    if let Some(orientation) = orientation {
        img.apply_orientation(orientation);
    }
    Ok(Preview::Raster {
        width: img.width() as usize,
        height: img.height() as usize,
        rgba: img.into_rgba8().into_raw(),
        pages: 1,
    })
}

fn svg(path: &Path, edge: u32) -> Result<Preview> {
    use resvg::{tiny_skia, usvg};
    let mut data = String::new();
    File::open(path)
        .map_err(message)?
        .take(2 * MIB)
        .read_to_string(&mut data)
        .map_err(message)?;
    // Disable even the default resolver. Relative paths, absolute paths and
    // embedded references must never cause further file or network reads.
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let xml = usvg::roxmltree::Document::parse_with_options(
        &data,
        usvg::roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 100_000,
        },
    )
    .map_err(message)?;
    let tree = usvg::Tree::from_xmltree(&xml, &options).map_err(message)?;
    let size = tree.size();
    let (w, h) = fit(size.width(), size.height(), edge);
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("Invalid SVG size.")?;
    let transform =
        tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let mut rgba = pixmap.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        if a > 0 && a < 255 {
            for channel in &mut px[..3] {
                *channel = ((u16::from(*channel) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Ok(Preview::Raster {
        width: w as usize,
        height: h as usize,
        rgba,
        pages: 1,
    })
}

fn text(path: &Path) -> Result<Preview> {
    let mut data = Vec::new();
    File::open(path)
        .map_err(message)?
        .take(TEXT_LIMIT as u64 + 1)
        .read_to_end(&mut data)
        .map_err(message)?;
    let clipped = data.len() > TEXT_LIMIT;
    data.truncate(TEXT_LIMIT);
    let mut body = if data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]) {
        let little = data[0] == 0xff;
        let units: Vec<_> = data[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| {
                if little {
                    u16::from_le_bytes(*b)
                } else {
                    u16::from_be_bytes(*b)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        let raw = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data);
        match std::str::from_utf8(raw) {
            Ok(s) => s.to_owned(),
            Err(e) if clipped && e.error_len().is_none() => {
                String::from_utf8_lossy(&raw[..e.valid_up_to()]).into_owned()
            }
            Err(_) => return Ok(Preview::Unsupported),
        }
    };
    if body.contains('\0')
        || body
            .chars()
            .filter(|c| c.is_control() && !c.is_whitespace())
            .count()
            > body.len() / 100
    {
        return Ok(Preview::Unsupported);
    }
    if clipped {
        body.push_str("\n\n… Showing the first 64 KiB");
    }
    Ok(Preview::Text(body))
}

type Archive = ZipArchive<BufReader<File>>;

// Validate directory budgets before the ZIP reader allocates its index.
// The list is read entirely from metadata. Members are never extracted.
fn open_archive(path: &Path, size: u64) -> Result<Archive> {
    if !(22..=512 * MIB).contains(&size) {
        return Err("ZIP preview requires an archive of at most 512 MiB.".into());
    }
    let mut file = File::open(path).map_err(message)?;
    let mut tail = vec![0; size.min(65_535 + 22 + 20) as usize];
    file.seek(SeekFrom::End(-(tail.len() as i64)))
        .map_err(message)?;
    file.read_exact(&mut tail).map_err(message)?;
    let offset = tail
        .windows(22)
        .rposition(|record| record.starts_with(b"PK\x05\x06"))
        .ok_or("Cannot find the ZIP directory.")?;
    let eocd = &tail[offset..];
    let entries = u16::from_le_bytes([eocd[10], eocd[11]]);
    let directory_size = u32::from_le_bytes([eocd[12], eocd[13], eocd[14], eocd[15]]);
    if entries > 20_000
        || directory_size > 8 * MIB as u32
        || (offset >= 20 && tail[offset - 20..].starts_with(b"PK\x06\x07"))
    {
        return Err("ZIP64 and large ZIP directories cannot be previewed.".into());
    }
    file.rewind().map_err(message)?;
    ZipArchive::new(BufReader::new(file)).map_err(message)
}

// Slicers and office applications often save a ready-made cover. Prefer
// that tiny image over decoding a whole assembly just to draw a grid tile.
fn embedded_thumbnail(path: &Path, size: u64, edge: u32) -> Option<Preview> {
    let mut zip = open_archive(path, size).ok()?;
    let candidates = [
        "Metadata/plate_1.png",
        "Metadata/thumbnail.png",
        "Metadata/plate_1_small.png",
        "Metadata/thumbnail.jpg",
        "Thumbnails/thumbnail.png",
        "docProps/thumbnail.jpeg",
        "docProps/thumbnail.jpg",
        "docProps/thumbnail.png",
        "thumbnail.png",
    ];
    let index = candidates
        .iter()
        .find_map(|name| zip.index_for_name(name))?;
    let member = zip.by_index(index).ok()?;
    if member.size() > 4 * MIB {
        return None;
    }
    let mut data = Vec::new();
    member.take(4 * MIB + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 > 4 * MIB {
        return None;
    }
    let reader = ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return None;
    }
    decode_image(reader, edge, 4_194_304).ok()
}

fn archive(path: &Path, ext: &str, size: u64) -> Result<Preview> {
    let mut zip = open_archive(path, size)?;
    let mut budget = MAX_XML * 2;
    let mut member = |name: &str| -> Result<Vec<u8>> {
        let file = zip.by_name(name).map_err(message)?;
        if file.size() > MAX_XML.min(budget) {
            return Err("Document content exceeds the text preview limit.".into());
        }
        let mut bytes = Vec::new();
        file.take(MAX_XML.min(budget) + 1)
            .read_to_end(&mut bytes)
            .map_err(message)?;
        if bytes.len() as u64 > MAX_XML.min(budget) {
            return Err("Document content exceeds the text preview limit.".into());
        }
        budget -= bytes.len() as u64;
        Ok(bytes)
    };
    let mut body = match ext {
        "docx" | "docm" | "dotx" => {
            xml_text(&member("word/document.xml")?, XmlKind::Document, &[])?.0
        }
        "odt" | "ods" | "odp" => xml_text(&member("content.xml")?, XmlKind::OpenDocument, &[])?.0,
        "xlsx" | "xlsm" => {
            let shared = match member("xl/sharedStrings.xml") {
                Ok(bytes) => xml_text(&bytes, XmlKind::SharedStrings, &[])?.1,
                Err(_) => Vec::new(),
            };
            let sheet = member("xl/worksheets/sheet1.xml")?;
            let (values, _) = xml_text(&sheet, XmlKind::Sheet, &shared)?;
            format!("Sheet 1  ·  Stored cell values\n\n{values}")
        }
        "pptx" | "pptm" => {
            let mut result = String::new();
            for n in 1..=12 {
                let bytes = match member(&format!("ppt/slides/slide{n}.xml")) {
                    Ok(bytes) => bytes,
                    Err(_) if n > 1 => break,
                    Err(error) => return Err(error),
                };
                let slide = xml_text(&bytes, XmlKind::Document, &[])?.0;
                result.push_str(&format!("Slide {n}\n{}\n\n", slide.trim()));
                if result.len() >= TEXT_LIMIT {
                    break;
                }
            }
            if zip.index_for_name("ppt/slides/slide13.xml").is_some() {
                result.push_str("… Showing the first 12 slides");
            }
            result
        }
        _ => {
            let mut result = format!("{} entries\n\n", zip.len());
            for (i, name) in zip.file_names().enumerate() {
                if i >= 500 || result.len() >= TEXT_LIMIT {
                    result.push_str(&format!("… {} more entries", zip.len() - i));
                    break;
                }
                let name = name.map_err(message)?;
                let mut chars = name.chars().filter(|c| !c.is_control());
                result.extend(chars.by_ref().take(256));
                if chars.next().is_some() {
                    result.push('…');
                }
                result.push('\n');
            }
            result
        }
    };
    if body.trim().is_empty() {
        return Ok(Preview::Unsupported);
    }
    if body.len() >= TEXT_LIMIT {
        body.truncate(body.floor_char_boundary(TEXT_LIMIT));
        body.push_str("\n\n… Showing the first 64 KiB");
    }
    Ok(Preview::Text(body))
}

#[derive(Clone, Copy, PartialEq)]
enum XmlKind {
    Document,
    OpenDocument,
    SharedStrings,
    Sheet,
}

// Read visible runs only. Do not resolve external entities, follow document
// relationships, evaluate formulas or load embedded objects and macros.
fn xml_text(xml: &[u8], kind: XmlKind, shared: &[String]) -> Result<(String, Vec<String>)> {
    let mut reader = Reader::from_reader(xml);
    let mut out = String::new();
    let mut strings = Vec::new();
    let mut value = String::new();
    let mut capture = false;
    let mut shared_cell = false;
    let mut row_column = 0;
    let mut cell_column = 0;
    loop {
        match reader.read_event().map_err(message)? {
            Event::Start(tag) => match tag.local_name().as_ref() {
                b"p" | b"h" if kind == XmlKind::OpenDocument => capture = true,
                b"t" if kind != XmlKind::OpenDocument => capture = true,
                b"v" if kind == XmlKind::Sheet => capture = true,
                b"si" if kind == XmlKind::SharedStrings => value.clear(),
                b"c" if kind == XmlKind::Sheet => {
                    value.clear();
                    shared_cell = false;
                    cell_column = row_column + 1;
                    for attr in tag.attributes().flatten() {
                        match attr.key.as_ref() {
                            b"t" => shared_cell = attr.value.as_ref() == b"s",
                            b"r" => {
                                let col = attr
                                    .value
                                    .iter()
                                    .take_while(|c| c.is_ascii_uppercase())
                                    .take(3)
                                    .fold(0usize, |n, c| n * 26 + (c - b'A' + 1) as usize);
                                if col > 0 {
                                    cell_column = col;
                                }
                            }
                            _ => (),
                        }
                    }
                }
                _ => (),
            },
            Event::Text(t) if capture => value.push_str(&t.decode().map_err(message)?),
            Event::CData(t) if capture => value.push_str(&t.decode().map_err(message)?),
            Event::GeneralRef(entity) if capture => {
                if let Some(c) = entity.resolve_char_ref().map_err(message)? {
                    value.push(c);
                } else if let Some(s) =
                    quick_xml::escape::resolve_xml_entity(&entity.decode().map_err(message)?)
                {
                    value.push_str(s);
                }
            }
            Event::Empty(tag) => match tag.local_name().as_ref() {
                b"br" | b"cr" | b"line-break" => value.push('\n'),
                b"tab" => value.push_str("    "),
                b"s" if kind == XmlKind::OpenDocument => value.push(' '),
                _ => (),
            },
            Event::End(tag) => match tag.local_name().as_ref() {
                b"t" | b"v" if kind != XmlKind::OpenDocument => capture = false,
                b"p" | b"h" if matches!(kind, XmlKind::OpenDocument | XmlKind::Document) => {
                    capture = false;
                    out.push_str(&value);
                    out.push('\n');
                    value.clear();
                }
                b"si" if kind == XmlKind::SharedStrings => {
                    strings.push(std::mem::take(&mut value));
                    if strings.len() >= 50_000 {
                        break;
                    }
                }
                b"c" if kind == XmlKind::Sheet => {
                    if row_column > 0 {
                        out.push_str("  |  ");
                    }
                    if cell_column > row_column + 1 {
                        out.push_str("…  |  ");
                    }
                    if shared_cell {
                        let cell = value.parse::<usize>().ok().and_then(|i| shared.get(i));
                        out.push_str(cell.map_or("…", String::as_str));
                    } else {
                        out.push_str(&value);
                    }
                    row_column = cell_column;
                    value.clear();
                }
                b"row" if kind == XmlKind::Sheet => {
                    out.push('\n');
                    row_column = 0;
                }
                _ => (),
            },
            Event::DocType(_) => return Err("Document type declarations are disabled.".into()),
            Event::Eof => break,
            _ => (),
        }
        if out.len() >= TEXT_LIMIT {
            break;
        }
    }
    Ok((out, strings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(ext: &str, data: &[u8]) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let name = format!(
                "Lumen preview {} {}.{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
                ext
            );
            let path = std::env::temp_dir().join(name);
            File::create_new(&path).unwrap().write_all(data).unwrap();
            Self(path)
        }

        fn archive(ext: &str, members: &[(&str, &str)]) -> Self {
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (name, data) in members {
                writer
                    .start_file(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(data.as_bytes()).unwrap();
            }
            Self::new(ext, writer.finish().unwrap().get_ref())
        }

        fn body(&self) -> String {
            match load(&self.0, 0, 256).unwrap() {
                Preview::Text(body) => body,
                _ => panic!("Expected text"),
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn only_local_drives_are_previewed() {
        assert!(is_local(&std::env::temp_dir()));
        assert!(!is_local(Path::new(r"\\server\share\example.jpg")));
        assert!(!is_local(Path::new(r"\\?\UNC\server\share\example.txt")));
        assert!(!is_local(Path::new(r"\\.\PhysicalDrive0")));
    }

    #[test]
    fn text_is_bounded_and_bom_aware() {
        let mut data = vec![b'a'; TEXT_LIMIT - 1];
        data.extend_from_slice("è".as_bytes());
        let body = Fixture::new("md", &data).body();
        assert!(body.ends_with("64 KiB") && !body.contains('\u{fffd}'));
        assert_eq!(Fixture::new("txt", b"\xff\xfeW\0i\0n\0").body(), "Win");
        assert_eq!(Fixture::new("txt", b"\xfe\xff\0W\0i\0n").body(), "Win");
        assert_eq!(Fixture::new("txt", b"\xef\xbb\xbfplain").body(), "plain");
        let binary = Fixture::new("bin", b"abc\0def");
        assert!(matches!(
            load(&binary.0, 0, 128).unwrap(),
            Preview::Unsupported
        ));
    }

    #[test]
    fn zip_is_listed_without_extraction() {
        let zip = Fixture::archive("zip", &[("a.txt", "hidden body"), ("../b", "hidden body")]);
        let text = zip.body();
        assert!(
            text.contains("2 entries") && text.contains("../b") && !text.contains("hidden body")
        );
        let invalid = Fixture::new("zip", b"invalid");
        assert!(load(&invalid.0, 0, 256).is_err());
    }

    #[test]
    fn zip_preview_preserves_unicode_and_lists_only_names() {
        let zip = Fixture::archive(
            "zip",
            &[("caf\u{e9}/part.stl", "private model"), ("\u{8449}.txt", "private note")],
        );
        let text = zip.body();
        assert!(text.contains("caf\u{e9}/part.stl"));
        assert!(text.contains("\u{8449}.txt"));
        assert!(!text.contains("private"));
    }

    #[test]
    fn document_runs_entities_and_slides() {
        let doc = Fixture::archive(
            "docx",
            &[(
                "word/document.xml",
                "<w:p><w:r><w:t>A &amp; B</w:t><w:br/><w:t>Done&#33;</w:t></w:r></w:p>",
            )],
        );
        assert_eq!(doc.body().trim(), "A & B\nDone!");
        let slides = Fixture::archive(
            "pptx",
            &[
                ("ppt/slides/slide2.xml", "<a:p><a:t>World</a:t></a:p>"),
                ("ppt/slides/slide1.xml", "<a:p><a:t>Hello</a:t></a:p>"),
            ],
        );
        assert_eq!(slides.body().trim(), "Slide 1\nHello\n\nSlide 2\nWorld");
        let bad = Fixture::archive("docx", &[("word/document.xml", "<!DOCTYPE doc><w:p/>")]);
        assert!(load(&bad.0, 0, 256).is_err());
    }

    #[test]
    fn worksheet_uses_shared_strings_and_cached_values() {
        let sheet = Fixture::archive(
            "xlsx",
            &[
                (
                    "xl/sharedStrings.xml",
                    "<sst><si><t>Item</t></si><si><t>Part</t><t>s</t></si></sst>",
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<sheetData><row><c t="s"><v>1</v></c><c><f>1+2</f><v>3</v></c></row></sheetData>"#,
                ),
            ],
        );
        let body = sheet.body();
        assert!(body.contains("Parts  |  3") && !body.contains("1+2"));
    }

    #[test]
    fn worksheet_reads_cell_attributes_in_any_order() {
        let sheet = Fixture::archive(
            "xlsx",
            &[
                ("xl/sharedStrings.xml", "<sst><si><t>Qty</t></si></sst>"),
                (
                    "xl/worksheets/sheet1.xml",
                    concat!(
                        r#"<sheetData><row><c s="2" r="A1" t="s"><v>0</v></c>"#,
                        r#"<c t="n" s="1" r="B1"><v>42</v></c></row></sheetData>"#,
                    ),
                ),
            ],
        );
        assert!(sheet.body().contains("Qty  |  42"));
    }

    #[test]
    fn oversized_office_member_is_refused_before_decompression() {
        let doc = Fixture::archive(
            "docx",
            &[("word/document.xml", &" ".repeat(MAX_XML as usize + 1))],
        );
        assert!(load(&doc.0, 0, 128).is_err());
    }

    fn expect_raster(preview: Preview, w: usize, h: usize, count: usize) -> Vec<u8> {
        match preview {
            Preview::Raster {
                width,
                height,
                rgba,
                pages,
            } => {
                assert_eq!((width, height, pages, rgba.len()), (w, h, count, w * h * 4));
                rgba
            }
            _ => panic!("Expected a raster"),
        }
    }

    #[test]
    fn png_uses_bounded_rgba_and_preserves_alpha() {
        let image = Fixture::new("png", &[]);
        image::RgbaImage::from_pixel(80, 40, image::Rgba([255, 0, 0, 128]))
            .save(&image.0)
            .unwrap();
        let rgba = expect_raster(load(&image.0, 0, 40).unwrap(), 40, 20, 1);
        assert_eq!(&rgba[..4], &[255, 0, 0, 128]);
        expect_raster(thumbnail(&image.0, 16).unwrap(), 16, 8, 1);
        assert!(check_dimensions(32_768, 32_768).is_err());
    }

    #[test]
    fn embedded_plate_thumbnail_does_not_need_mesh_data() {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file(
                "Metadata/plate_1.png",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        let png = image::codecs::png::PngEncoder::new(&mut writer);
        image::ImageEncoder::write_image(
            png,
            &[0, 170, 255, 255],
            1,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        let archive = Fixture::new("3mf", writer.finish().unwrap().get_ref());
        assert_eq!(
            expect_raster(thumbnail(&archive.0, 120).unwrap(), 1, 1, 1),
            [0, 170, 255, 255]
        );
    }

    #[test]
    fn svg_produces_straight_alpha() {
        let svg = Fixture::new(
            "svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="25">
            <rect width="50" height="25" fill="red" fill-opacity="0.5"/></svg>"#,
        );
        let rgba = expect_raster(load(&svg.0, 0, 40).unwrap(), 40, 20, 1);
        assert_eq!(&rgba[..4], &[255, 0, 0, 128]);
        let dtd = Fixture::new(
            "svg",
            br#"<!DOCTYPE svg [<!ENTITY line "Sample">]>
            <svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" />"#,
        );
        assert!(load(&dtd.0, 0, 10).is_err());
    }

    fn two_pages() -> String {
        use std::fmt::Write;
        fn stream(data: &str) -> String {
            format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len())
        }
        let mut result = String::from("%PDF-1.4\n");
        let mut xref = String::from("xref\n0 7\n0000000000 65535 f \n");
        for (index, obj) in [
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources <<>> /Contents 5 0 R >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] /Resources <<>> /Contents 6 0 R >>".into(),
            stream("1 0 0 rg 0 0 200 100 re f"),
            stream("0 0 1 rg 0 0 100 200 re f"),
        ].into_iter().enumerate() {
            writeln!(xref, "{:010} 00000 n ", result.len()).unwrap();
            writeln!(result, "{} 0 obj\n{obj}\nendobj", index + 1).unwrap();
        }
        let start = result.len();
        format!("{result}{xref}trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n")
    }

    #[test]
    fn winrt_pdf_pages_are_distinct_and_bounds_checked() {
        let pdf = Fixture::new("pdf", two_pages().as_bytes());
        let red = expect_raster(load(&pdf.0, 0, 256).unwrap(), 256, 128, 2);
        let blue = expect_raster(load(&pdf.0, 1, 256).unwrap(), 128, 256, 2);
        let i = (64 * 256 + 64) * 4;
        assert!(red[i] > 200 && red[i + 2] < 20 && red[i + 3] == 255);
        assert!(blue[i + 2] > 200 && blue[i] < 20 && blue[i + 3] == 255);
        assert!(load(&pdf.0, 2, 256).is_err());
    }
}
