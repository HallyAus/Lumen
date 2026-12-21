//! Optional, per-session preview companion for Windows Explorer.
//! Ctrl+Alt+Space is an explicit registered shortcut. Plain Space remains
//! available for typing and accessibility in every other application.
use std::{
    ffi::OsString,
    mem::size_of,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::Command,
};
use windows::{
    core::{w, Interface, HSTRING},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::{
            Com::{CoCreateInstance, CoTaskMemFree, IServiceProvider, CLSCTX_LOCAL_SERVER},
            Ole::{OleInitialize, OleUninitialize},
            Variant::VARIANT,
        },
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
};

const SHORTCUT: i32 = 1;
const TRAY_EVENT: u32 = WM_APP + 41;
const TRAY_ACTION: u32 = WM_APP + 42;
const RESTORE_TRAY: u32 = WM_APP + 43;

fn class_name(hwnd: HWND) -> String {
    let mut text = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut text) };
    String::from_utf16_lossy(&text[..len as usize])
}

fn list_focused(frame: &str, control: &str, caret: bool, flags: GUITHREADINFO_FLAGS) -> bool {
    matches!(frame, "CabinetWClass" | "ExploreWClass")
        && matches!(
            control,
            "DirectUIHWND" | "SysListView32" | "SHELLDLL_DefView"
        )
        && !caret
        && flags.0 == 0
}

fn explorer_focus() -> Option<(HWND, HWND)> {
    unsafe {
        let frame = GetForegroundWindow();
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(0, &mut info).ok()?;
        if frame != info.hwndActive || !IsChild(frame, info.hwndFocus).as_bool() {
            return None;
        }
        list_focused(
            &class_name(frame),
            &class_name(info.hwndFocus),
            !info.hwndCaret.is_invalid(),
            info.flags,
        )
        .then_some((frame, info.hwndFocus))
    }
}

// Windows 11 tabs may share an outer frame. Match the visible view containing
// the focused control before requesting any selection from that tab.
fn selected_in_view(
    windows: &IShellWindows,
    index: i32,
    frame: HWND,
    focus: HWND,
) -> Option<PathBuf> {
    unsafe {
        let dispatch = windows.Item(&VARIANT::from(index)).ok()?;
        let web = dispatch.cast::<IWebBrowser2>().ok()?;
        let tab = HWND(web.HWND().ok()?.0 as *mut _);
        if tab != frame && GetAncestor(tab, GA_ROOT) != frame {
            return None;
        }
        let services = dispatch.cast::<IServiceProvider>().ok()?;
        let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser).ok()?;
        let view = browser.QueryActiveShellView().ok()?;
        let hwnd = view.GetWindow().ok()?;
        if !IsWindowVisible(hwnd).as_bool() || (hwnd != focus && !IsChild(hwnd, focus).as_bool()) {
            return None;
        }
        let selected = view.cast::<IFolderView2>().ok()?.GetSelection(false).ok()?;
        if selected.GetCount().ok()? != 1 {
            return None;
        }
        let file = selected.GetItemAt(0).ok()?;
        let raw = file.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        if raw.is_null() {
            return None;
        }
        let path = PathBuf::from(OsString::from_wide(raw.as_wide()));
        CoTaskMemFree(Some(raw.0.cast()));
        (path.is_absolute() && path.is_file()).then_some(path)
    }
}

fn selected_file() -> Option<PathBuf> {
    let (frame, focus) = explorer_focus()?;
    let windows: IShellWindows =
        unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER).ok()? };
    let count = unsafe { windows.Count().ok()? };
    let file = (0..count).find_map(|i| selected_in_view(&windows, i, frame, focus))?;
    (explorer_focus() == Some((frame, focus))).then_some(file)
}

fn launch_command(exe: &Path, selection: Option<&Path>) -> Command {
    let mut command = Command::new(exe);
    if let Some(path) = selection {
        command.arg("--peek").arg(path);
    }
    command
}

fn error(message: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("Lumen Explorer companion"),
            MB_OK | MB_ICONWARNING,
        );
    }
}

fn launch(exe: &Path, selection: Option<&Path>) {
    if let Err(e) = launch_command(exe, selection).spawn() {
        error(&format!("Could not start Lumen.\n\n{e}"));
    }
}

// Only enqueue work here. The STA message loop performs COM calls and menu
// actions outside the window procedure, avoiding reentrant shell callbacks.
unsafe extern "system" fn tray_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    taskbar_created: usize,
) -> LRESULT {
    match message {
        TRAY_EVENT => {
            let _ = PostMessageW(None, TRAY_ACTION, wp, lp);
        }
        WM_CLOSE => PostQuitMessage(0),
        WM_ENDSESSION if wp.0 != 0 => PostQuitMessage(0),
        _ if taskbar_created != 0 && message as usize == taskbar_created => {
            let _ = PostMessageW(None, RESTORE_TRAY, wp, lp);
        }
        _ => return DefSubclassProc(hwnd, message, wp, lp),
    }
    LRESULT(0)
}

struct Tray {
    data: NOTIFYICONDATAW,
    custom_icon: bool,
    registered: bool,
    visible: bool,
}

impl Tray {
    fn create(exe: &Path) -> Result<Self, String> {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Lumen Explorer companion"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
            .map_err(|e| e.to_string())?;
            let mut tray = Self {
                data: NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 1,
                    uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                    uCallbackMessage: TRAY_EVENT,
                    ..Default::default()
                },
                custom_icon: false,
                registered: false,
                visible: false,
            };
            let created = RegisterWindowMessageW(w!("TaskbarCreated"));
            if !SetWindowSubclass(hwnd, Some(tray_proc), 1, created as usize).as_bool() {
                return Err("Windows could not create the companion menu.".into());
            }
            RegisterHotKey(None, SHORTCUT, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32)
                .map_err(|_| "Ctrl+Alt+Space is unavailable. Lumen companion or another app may already be using it.".to_string())?;
            tray.registered = true;
            let extracted = ExtractIconExW(
                &HSTRING::from(exe.as_os_str()),
                -101,
                None,
                Some(&mut tray.data.hIcon),
                1,
            );
            tray.custom_icon = extracted == 1 && !tray.data.hIcon.is_invalid();
            if !tray.custom_icon {
                tray.data.hIcon = LoadIconW(None, IDI_APPLICATION).map_err(|e| e.to_string())?;
            }
            let tip = "Lumen • Preview a file in Explorer with Ctrl+Alt+Space";
            for (dst, src) in tray.data.szTip.iter_mut().zip(tip.encode_utf16()) {
                *dst = src;
            }
            tray.show()?;
            Ok(tray)
        }
    }

    fn show(&mut self) -> Result<(), String> {
        self.visible = unsafe { Shell_NotifyIconW(NIM_ADD, &self.data).as_bool() };
        if self.visible {
            Ok(())
        } else {
            Err(
                "Windows could not display the companion tray icon. The companion will exit."
                    .into(),
            )
        }
    }

    fn menu(&self) -> windows::core::Result<i32> {
        unsafe {
            let mut point = POINT::default();
            GetCursorPos(&mut point)?;
            let menu = CreatePopupMenu()?;
            let result = (|| {
                AppendMenuW(
                    menu,
                    MF_STRING | MF_DISABLED,
                    0,
                    w!("Explorer preview\tCtrl+Alt+Space"),
                )?;
                AppendMenuW(menu, MF_STRING, 1, w!("Open Lumen"))?;
                AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
                AppendMenuW(menu, MF_STRING, 2, w!("Exit companion"))?;
                let hwnd = self.data.hWnd;
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let _ = SetForegroundWindow(hwnd);
                let id = TrackPopupMenuEx(
                    menu,
                    (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
                    point.x,
                    point.y,
                    hwnd,
                    None,
                )
                .0;
                let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                let _ = ShowWindow(hwnd, SW_HIDE);
                Ok(id)
            })();
            let _ = DestroyMenu(menu);
            result
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            if self.registered {
                let _ = UnregisterHotKey(None, SHORTCUT);
            }
            if self.visible {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            }
            if self.custom_icon {
                let _ = DestroyIcon(self.data.hIcon);
            }
            let _ = RemoveWindowSubclass(self.data.hWnd, Some(tray_proc), 1);
            let _ = DestroyWindow(self.data.hWnd);
        }
    }
}

fn listen() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut tray = Tray::create(&exe)?;
    let mut msg = MSG::default();
    loop {
        match unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 {
            0 => break,
            -1 => return Err("Windows stopped the companion message loop.".into()),
            _ => {}
        }
        match msg.message {
            WM_HOTKEY if msg.wParam.0 == SHORTCUT as usize => {
                if let Some(file) = selected_file() {
                    launch(&exe, Some(&file));
                }
            }
            RESTORE_TRAY => tray.show()?,
            TRAY_ACTION => match msg.lParam.0 as u32 {
                WM_LBUTTONUP => launch(&exe, None),
                WM_RBUTTONUP | WM_CONTEXTMENU => match tray.menu().map_err(|e| e.to_string())? {
                    1 => launch(&exe, None),
                    2 => break,
                    _ => {}
                },
                _ => {}
            },
            _ => unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            },
        }
    }
    Ok(())
}

pub fn run() {
    unsafe {
        if let Err(e) = OleInitialize(None) {
            error(&format!(
                "Could not initialise Windows Explorer support.\n\n{e}"
            ));
            return;
        }
        let result = listen();
        OleUninitialize();
        if let Err(e) = result {
            error(&e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_gate_refuses_typing_menus_and_non_explorer_windows() {
        let clear = GUITHREADINFO_FLAGS(0);
        assert!(list_focused("CabinetWClass", "DirectUIHWND", false, clear));
        assert!(list_focused("ExploreWClass", "SysListView32", false, clear));
        assert!(!list_focused("CabinetWClass", "Edit", false, clear));
        assert!(!list_focused("CabinetWClass", "DirectUIHWND", true, clear));
        assert!(!list_focused(
            "CabinetWClass",
            "DirectUIHWND",
            false,
            GUI_INMENUMODE
        ));
        assert!(!list_focused("Other", "DirectUIHWND", false, clear));
    }

    #[test]
    fn the_selection_is_one_argument_and_is_never_executed() {
        let exe = Path::new(r"D:\Tools\Lumen.exe");
        let file = Path::new(r"C:\Files\A & B %TEMP% (東京).cmd");
        let command = launch_command(exe, Some(file));
        assert_eq!(command.get_program(), exe);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [std::ffi::OsStr::new("--peek"), file.as_os_str()]
        );
        assert_eq!(launch_command(exe, None).get_args().count(), 0);
    }
}
