//! Native hit testing for Lumen's integrated title row. Winit's undecorated
//! top-level Windows window retains the system menu, caption and sizing styles.
//! It also handles WM_NCCALCSIZE (including the maximised work area), DPI,
//! minimum size, fullscreen and close requests. Leave all of those to winit.
use std::{cell::Cell, mem::size_of};

use egui::{pos2, Context, Rect};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{InvalidateRect, ScreenToClient},
    UI::{
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        Input::KeyboardAndMouse::{
            GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TME_NONCLIENT,
            TRACKMOUSEEVENT, VK_SPACE,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const SUBCLASS: usize = 122;

#[derive(Clone, Copy)]
struct Frame {
    hwnd: HWND,
    drag: Rect,
    maximise: Rect,
    scale: f32,
    hover: bool,
    pressed: bool,
}

// One main viewport per process. Copy the small state before any Win32 call
// that could dispatch another message, never holding a borrow across callbacks.
thread_local! {
    static FRAME: Cell<Option<Frame>> = const { Cell::new(None) };
}

/// # Safety
/// Call on the owning UI thread with the live root viewport handle.
pub unsafe fn install(hwnd: HWND) -> bool {
    if FRAME.get().is_some() || !SetWindowSubclass(hwnd, Some(window_proc), SUBCLASS, 0).as_bool() {
        return false;
    }
    FRAME.set(Some(Frame {
        hwnd,
        drag: Rect::NOTHING,
        maximise: Rect::NOTHING,
        scale: 1.,
        hover: false,
        pressed: false,
    }));
    true
}

/// Rectangles are in egui points, relative to the main viewport. Only empty
/// space belongs in drag. Use Rect::NOTHING for hidden controls.
pub fn layout(ctx: &Context, drag: Rect, maximise: Rect) -> bool {
    let Some(mut frame) = FRAME.get() else {
        return false;
    };
    frame.drag = drag;
    frame.maximise = maximise;
    frame.scale = ctx.pixels_per_point();
    if !maximise.is_positive() {
        frame.hover = false;
    }
    FRAME.set(Some(frame));
    frame.hover
}

/// Ask Windows to open the same menu as Alt+Space, including its own
/// enabled/disabled command state. Posting avoids nesting a menu in egui.
pub fn system_menu() {
    if let Some(frame) = FRAME.get() {
        unsafe {
            let _ = PostMessageW(
                Some(frame.hwnd),
                WM_SYSCOMMAND,
                WPARAM(SC_KEYMENU as usize),
                LPARAM(VK_SPACE.0 as isize),
            );
        }
    }
}

fn point(lp: LPARAM) -> POINT {
    // Signed coordinates matter on secondary monitors left of or above primary.
    POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    }
}

fn hit(frame: Frame, pt: POINT, bounds: RECT, border: i32) -> u32 {
    if border > 0 {
        let left = pt.x < border;
        let right = pt.x >= bounds.right - border;
        let top = pt.y < border;
        let bottom = pt.y >= bounds.bottom - border;
        match (left, right, top, bottom) {
            (true, _, true, _) => return HTTOPLEFT,
            (_, true, true, _) => return HTTOPRIGHT,
            (true, _, _, true) => return HTBOTTOMLEFT,
            (_, true, _, true) => return HTBOTTOMRIGHT,
            (true, _, _, _) => return HTLEFT,
            (_, true, _, _) => return HTRIGHT,
            (_, _, true, _) => return HTTOP,
            (_, _, _, true) => return HTBOTTOM,
            _ => {}
        }
    }
    let pos = pos2(pt.x as f32 / frame.scale, pt.y as f32 / frame.scale);
    if frame.maximise.contains(pos) {
        HTMAXBUTTON // Windows 11 uses this to offer Snap Layouts.
    } else if frame.drag.contains(pos) {
        HTCAPTION // Windows owns drag, restore drag, double click and system menu.
    } else {
        HTCLIENT
    }
}

unsafe fn hit_test(frame: Frame, pt: POINT) -> u32 {
    let style = WINDOW_STYLE(GetWindowLongW(frame.hwnd, GWL_STYLE) as u32);
    let mut bounds = RECT::default();
    if !style.contains(WS_CAPTION) || GetClientRect(frame.hwnd, &mut bounds).is_err() {
        return HTCLIENT; // fullscreen
    }
    let edge = if style.contains(WS_THICKFRAME) && !IsZoomed(frame.hwnd).as_bool() {
        let dpi = GetDpiForWindow(frame.hwnd);
        GetSystemMetricsForDpi(SM_CXFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    } else {
        0
    };
    hit(frame, pt, bounds, edge)
}

unsafe fn hover(mut frame: Frame, hot: bool) {
    if frame.hover != hot {
        frame.hover = hot;
        FRAME.set(Some(frame));
        if hot && !frame.pressed {
            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_NONCLIENT,
                hwndTrack: frame.hwnd,
                dwHoverTime: 0,
            });
        }
        let _ = InvalidateRect(Some(frame.hwnd), None, false);
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let Some(mut frame) = FRAME.get().filter(|s| s.hwnd == hwnd) else {
        return DefSubclassProc(hwnd, msg, wp, lp);
    };
    match msg {
        WM_NCHITTEST => {
            let mut pt = point(lp);
            if ScreenToClient(hwnd, &mut pt).as_bool() {
                return LRESULT(hit_test(frame, pt) as isize);
            }
        }
        WM_NCMOUSEMOVE => hover(frame, wp.0 == HTMAXBUTTON as usize),
        WM_NCMOUSELEAVE if !frame.pressed => hover(frame, false),
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wp.0 == HTMAXBUTTON as usize => {
            SetCapture(hwnd);
            frame.pressed = GetCapture() == hwnd;
            FRAME.set(Some(frame));
            return LRESULT(0);
        }
        WM_MOUSEMOVE if frame.pressed => {
            hover(frame, hit_test(frame, point(lp)) == HTMAXBUTTON);
            return LRESULT(0);
        }
        WM_MOUSEMOVE if frame.hover => hover(frame, false),
        WM_LBUTTONUP if frame.pressed => {
            let clicked = hit_test(frame, point(lp)) == HTMAXBUTTON;
            frame.pressed = false;
            FRAME.set(Some(frame));
            hover(frame, false);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
                if clicked {
                    let command = if IsZoomed(hwnd).as_bool() {
                        SC_RESTORE
                    } else {
                        SC_MAXIMIZE
                    };
                    let _ = PostMessageW(
                        Some(hwnd),
                        WM_SYSCOMMAND,
                        WPARAM(command as usize),
                        LPARAM(0),
                    );
                }
            }
            return LRESULT(0);
        }
        WM_CANCELMODE | WM_CAPTURECHANGED if frame.pressed => {
            frame.pressed = false;
            FRAME.set(Some(frame));
            hover(frame, false);
        }
        WM_NCDESTROY => {
            FRAME.set(None);
            let _ = RemoveWindowSubclass(hwnd, Some(window_proc), SUBCLASS);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_title_and_resize_targets() {
        let frame = Frame {
            hwnd: HWND::default(),
            drag: Rect::from_min_max(pos2(70., 0.), pos2(270., 40.)),
            maximise: Rect::from_min_max(pos2(310., 0.), pos2(355., 40.)),
            scale: 1.5,
            hover: false,
            pressed: false,
        };
        let bounds = RECT {
            right: 600,
            bottom: 500,
            ..Default::default()
        };
        let target = |x, y, b| hit(frame, POINT { x, y }, bounds, b);
        assert_eq!(target(3, 3, 12), HTTOPLEFT);
        assert_eq!(target(599, 499, 12), HTBOTTOMRIGHT);
        assert_eq!(target(595, 85, 12), HTRIGHT);
        assert_eq!(target(220, 32, 12), HTCAPTION);
        assert_eq!(target(500, 32, 12), HTMAXBUTTON);
        assert_eq!(target(500, 2, 12), HTTOP);
        assert_eq!(target(500, 2, 0), HTMAXBUTTON);
        assert_eq!(target(49, 30, 12), HTCLIENT);
        assert_eq!(target(500, 60 + 1, 0), HTCLIENT);
        let p = point(LPARAM(0xfffe_fffdi64 as isize));
        assert_eq!((p.x, p.y), (-3, -2));
    }
}
