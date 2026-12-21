//! A small set of native icons, loaded once on a shell worker. For files we
//! ask for the registered type using a placeholder name, never a real file.
use egui::{ColorImage, Context, Id, Rect, TextureHandle, TextureOptions, Ui};
use std::{mem::size_of, path::PathBuf};
use windows::{
    core::HSTRING,
    Win32::{
        Graphics::Gdi::*,
        Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL},
        System::Ole::{OleInitialize, OleUninitialize},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

pub fn paint(ui: &Ui, r: Rect, key: &str) -> bool {
    let icon = ui
        .ctx()
        .data(|d| d.get_temp::<TextureHandle>(Id::new(("shell-icon", key))));
    if let Some(h) = icon {
        crate::style::paint_image(ui, h.id(), r);
        true
    } else {
        false
    }
}
pub fn start(ctx: Context, places: Vec<(&'static str, PathBuf)>) {
    if cfg!(test) {
        return;
    }
    std::thread::spawn(move || unsafe {
        if OleInitialize(None).is_err() {
            return;
        }
        let put = |name: &str, h: HICON| {
            if h.is_invalid() {
                return;
            }
            let image = pixels(h);
            let _ = DestroyIcon(h);
            if let Some(img) = image {
                let handle = ctx.load_texture("shell", img, TextureOptions::LINEAR);
                ctx.data_mut(|d| d.insert_temp(Id::new(("shell-icon", name)), handle));
                ctx.request_repaint();
            }
        };
        for (key, id) in [
            ("dir", SIID_FOLDER),
            ("This PC", SIID_DESKTOPPC),
            ("fixed", SIID_DRIVEFIXED),
            ("share", SIID_DRIVENET),
            ("Network", SIID_MYNETWORK),
        ] {
            let mut info = SHSTOCKICONINFO {
                cbSize: size_of::<SHSTOCKICONINFO>() as u32,
                ..Default::default()
            };
            if SHGetStockIconInfo(id, SHGSI_ICON | SHGSI_LARGEICON, &mut info).is_ok() {
                put(key, info.hIcon)
            }
        }
        for (name, path) in places {
            if name == "Home" || !crate::preview::is_local(&path) {
                continue;
            }
            let mut info = SHFILEINFOW::default();
            if SHGetFileInfoW(
                &HSTRING::from(path.as_os_str()),
                FILE_ATTRIBUTE_DIRECTORY,
                Some(&mut info),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            ) != 0
            {
                put(name, info.hIcon)
            }
        }
        for ext in [
            "pdf", "txt", "docx", "xlsx", "pptx", "zip", "jpeg", "jpg", "png", "mp4", "mp3", "csv",
            "doc", "xls", "ppt", "rtf", "7z", "rar", "webp", "gif",
        ] {
            let mut info = SHFILEINFOW::default();
            if SHGetFileInfoW(
                &HSTRING::from(format!("file.{ext}")),
                FILE_ATTRIBUTE_NORMAL,
                Some(&mut info),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
            ) != 0
            {
                put(ext, info.hIcon)
            }
        }
        OleUninitialize()
    });
}
unsafe fn pixels(icon: HICON) -> Option<ColorImage> {
    const N: i32 = 40;
    let dc = CreateCompatibleDC(None);
    if dc.is_invalid() {
        return None;
    }
    let header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: N,
            biHeight: -N,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = std::ptr::null_mut();
    let Ok(bitmap) = CreateDIBSection(Some(dc), &header, DIB_RGB_COLORS, &mut data, None, 0) else {
        let _ = DeleteDC(dc);
        return None;
    };
    let old = SelectObject(dc, HGDIOBJ(bitmap.0));
    let result = if !data.is_null() && !old.is_invalid() {
        let len = (N * N * 4) as usize;
        std::ptr::write_bytes(data.cast::<u8>(), 0, len);
        let ok = DrawIconEx(dc, 0, 0, icon, N, N, 0, None, DI_NORMAL).is_ok();
        let _ = GdiFlush();
        let buf = std::slice::from_raw_parts_mut(data.cast::<u8>(), len);
        for p in buf.as_chunks_mut::<4>().0 {
            p.swap(0, 2)
        }
        (ok && buf.as_chunks::<4>().0.iter().any(|p| p[3] != 0))
            .then(|| ColorImage::from_rgba_premultiplied([N as usize; 2], buf))
    } else {
        None
    };
    SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(bitmap.0));
    let _ = DeleteDC(dc);
    result
}
