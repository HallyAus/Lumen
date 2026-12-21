//! Windows file manager commands. Run each command on a worker thread.
//! All the COM interfaces and window handles stay on the owning apartment.
use std::{
    collections::HashSet,
    ffi::OsString,
    mem::size_of,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        process::CommandExt,
    },
    path::{Component, Path, PathBuf, Prefix},
    process::Command,
    ptr,
};
use windows::{
    core::{w, Interface, HSTRING, PCSTR, PCWSTR, PSTR},
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Storage::FileSystem::{GetDriveTypeW, GetVolumePathNameW, MoveFileExW, MOVE_FILE_FLAGS},
        System::{
            Com::{CoCreateInstance, CoTaskMemFree, IDataObject, CLSCTX_INPROC_SERVER},
            DataExchange::*,
            Memory::{
                GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
            },
            Ole::{OleInitialize, OleUninitialize, CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_MOVE},
        },
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
};

type Outcome<T = ()> = Result<T, String>;

fn win<T>(result: windows::core::Result<T>) -> Outcome<T> {
    result.map_err(|e| e.to_string())
}

struct Apartment;
impl Apartment {
    fn start() -> Outcome<Self> {
        unsafe { win(OleInitialize(None))? };
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { OleUninitialize() };
    }
}

// Only use our own foreground window as a dialog parent. Another application
// may already have focus by the time the background task starts.
fn app_window() -> Option<HWND> {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid == std::process::id()).then_some(hwnd)
    }
}

fn validate_name(name: &str) -> Outcome {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.encode_utf16().count() > 255
        || name.chars().any(|c| c < ' ' || r#"\/:*?"<>|"#.contains(c))
    {
        return Err(
            "Choose a valid Windows file name without a path, trailing dot or space.".into(),
        );
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    if matches!(
        stem.as_str(),
        "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
    ) || port.is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
    {
        return Err("That name is reserved by Windows.".into());
    }
    Ok(())
}

// Clipboard paths in particular are untrusted, even on the local machine.
// Keep file commands away from device namespaces, streams and ambiguous paths.
fn check_path(path: &Path, allow_root: bool) -> Outcome {
    let mut parts = path.components();
    let disk_or_share = matches!(parts.next(), Some(Component::Prefix(p)) if matches!(p.kind(),
        Prefix::Disk(_) | Prefix::UNC(..) | Prefix::VerbatimDisk(_) | Prefix::VerbatimUNC(..)));
    if !path.is_absolute()
        || !disk_or_share
        || (!allow_root && path.file_name().is_none())
        || path.as_os_str().as_encoded_bytes().contains(&0)
        || path
            .as_os_str()
            .as_encoded_bytes()
            .split(|b| matches!(b, b'/' | b'\\'))
            .any(|s| s == b"." || s == b"..")
    {
        return Err("Choose an absolute file or folder path.".into());
    }
    for component in parts {
        if let Component::Normal(name) = component {
            validate_name(&name.to_string_lossy())?;
        }
    }
    Ok(())
}

fn validate_selection(paths: &[PathBuf]) -> Outcome {
    if paths.is_empty() {
        return Err("Select at least one item.".into());
    }
    let mut unique = HashSet::with_capacity(paths.len());
    for path in paths {
        check_path(path, false)?;
        if !unique.insert(path.as_path()) {
            return Err("The same item was selected twice.".into());
        }
    }
    if paths.iter().any(|p| {
        p.ancestors()
            .skip(1)
            .any(|ancestor| unique.contains(ancestor))
    }) {
        return Err("Select the parent folder or its contents separately.".into());
    }
    Ok(())
}

pub fn new_folder(folder: &Path, name: &str) -> Outcome {
    validate_name(name)?;
    check_path(folder, true)?;
    std::fs::create_dir(folder.join(name)).map_err(|e| e.to_string())
}

pub fn new_text(folder: &Path, name: &str) -> Outcome {
    validate_name(name)?;
    check_path(folder, true)?;
    std::fs::File::create_new(folder.join(name))
        .map(drop)
        .map_err(|e| e.to_string())
}

pub fn rename(path: &Path, name: &str) -> Outcome {
    validate_name(name)?;
    check_path(path, false)?;
    let destination = path.with_file_name(name);
    if path.as_os_str() == destination.as_os_str() {
        return Ok(());
    }
    // Omitting MOVEFILE_REPLACE_EXISTING makes the no-clobber check atomic.
    // An existence check followed by fs::rename could overwrite a racing file.
    unsafe {
        win(MoveFileExW(
            &HSTRING::from(path.as_os_str()),
            &HSTRING::from(destination.as_os_str()),
            MOVE_FILE_FLAGS(0),
        ))
    }
}

fn execute(path: &Path, verb: PCWSTR) -> Outcome {
    check_path(path, true)?;
    let _sta = Apartment::start()?;
    let file = HSTRING::from(path.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_UNICODE | SEE_MASK_INVOKEIDLIST,
        hwnd: app_window().unwrap_or_default(),
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { win(ShellExecuteExW(&mut info)) }
}

pub fn open(path: &Path) -> Outcome {
    execute(path, PCWSTR::null())
}

pub fn properties(path: &Path) -> Outcome {
    execute(path, w!("properties"))
}

pub fn open_with(path: &Path) -> Outcome {
    check_path(path, false)?;
    let _sta = Apartment::start()?;
    let path = HSTRING::from(path.as_os_str());
    let info = OPENASINFO {
        pcszFile: PCWSTR(path.as_ptr()),
        oaifInFlags: OAIF_EXEC | OAIF_ALLOW_REGISTRATION,
        ..Default::default()
    };
    unsafe { win(SHOpenWithDialog(app_window(), &info)) }
}

pub fn terminal(folder: &Path) -> Outcome {
    check_path(folder, true)?;
    let _sta = Apartment::start()?;
    let system = unsafe {
        let raw = win(SHGetKnownFolderPath(
            &FOLDERID_System,
            KF_FLAG_DEFAULT,
            None,
        ))?;
        let folder = OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast()));
        PathBuf::from(folder)
    };
    // The folder is passed as the working directory, never as command text.
    Command::new(system.join(r"WindowsPowerShell\v1.0\powershell.exe"))
        .args(["-NoLogo", "-NoProfile"])
        .current_dir(folder)
        .creation_flags(0x10) // CREATE_NEW_CONSOLE
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

struct Pidl(*mut Common::ITEMIDLIST);
impl Pidl {
    fn parse(path: &Path) -> Outcome<Self> {
        check_path(path, true)?;
        let mut pidl = ptr::null_mut();
        unsafe {
            win(SHParseDisplayName(
                &HSTRING::from(path.as_os_str()),
                None,
                &mut pidl,
                0,
                None,
            ))?
        };
        Ok(Self(pidl))
    }
}
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

pub fn reveal(path: &Path) -> Outcome {
    let _sta = Apartment::start()?;
    let pidl = Pidl::parse(path)?;
    unsafe { win(SHOpenFolderAndSelectItems(pidl.0, None, 0)) }
}

fn drag_data(paths: &[PathBuf]) -> Outcome<IDataObject> {
    validate_selection(paths)?;
    let ids = paths
        .iter()
        .map(|p| Pidl::parse(p))
        .collect::<Outcome<Vec<_>>>()?;
    let refs = ids.iter().map(|id| id.0.cast_const()).collect::<Vec<_>>();
    unsafe {
        let array = win(SHCreateShellItemArrayFromIDLists(&refs))?;
        win(array.BindToHandler(None, &BHID_DataObject))
    }
}

/// Begin a native copy drag without changing the clipboard or letting a
/// destination request removal of the originals.
pub fn drag(paths: &[PathBuf]) -> Outcome {
    let Some(hwnd) = app_window() else {
        return Ok(());
    };
    let _sta = Apartment::start()?;
    let data = drag_data(paths)?;
    unsafe {
        // Slow shell extensions or a network path may have outlasted the
        // gesture. Never start a drag after the button has been released.
        if app_window() == Some(hwnd) && GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 {
            win(SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY))?;
        }
    }
    Ok(())
}

fn item(path: &Path) -> Outcome<IShellItem> {
    unsafe {
        win(SHCreateItemFromParsingName(
            &HSTRING::from(path.as_os_str()),
            None,
        ))
    }
}

fn file_operation(flags: FILEOPERATION_FLAGS) -> Outcome<IFileOperation> {
    unsafe {
        let operation: IFileOperation =
            win(CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER))?;
        if let Some(hwnd) = app_window() {
            win(operation.SetOwnerWindow(hwnd))?;
        }
        win(operation.SetOperationFlags(flags))?;
        Ok(operation)
    }
}

fn perform(operation: IFileOperation) -> Outcome {
    unsafe {
        let performed = operation.PerformOperations();
        let aborted = win(operation.GetAnyOperationsAborted())?;
        win(performed)?;
        if aborted.as_bool() {
            return Err("Operation cancelled or incomplete. Some items may have changed.".into());
        }
    }
    Ok(())
}

// Preserve the system undo history and native conflict, progress and cancel
// dialogs. Do not implicitly operate on a linked HTML resources folder.
fn interactive() -> FILEOPERATION_FLAGS {
    FOFX_ADDUNDORECORD | FOF_NO_CONNECTED_ELEMENTS | FOF_WANTNUKEWARNING
}

pub fn transfer(paths: &[PathBuf], dest: &Path, moving: bool) -> Outcome {
    transfer_with(paths, dest, moving, interactive())
}

fn transfer_with(
    paths: &[PathBuf],
    dest: &Path,
    moving: bool,
    flags: FILEOPERATION_FLAGS,
) -> Outcome {
    validate_selection(paths)?;
    check_path(dest, true)?;
    if !dest.is_dir() {
        return Err("Choose an existing destination folder.".into());
    }
    if paths.iter().any(|p| dest.starts_with(p)) {
        return Err("A folder cannot be placed inside itself.".into());
    }
    let same_folder = paths.iter().all(|p| p.parent() == Some(dest));
    if same_folder && moving {
        return Ok(());
    }
    let _sta = Apartment::start()?;
    let flags = if same_folder {
        flags | FOF_RENAMEONCOLLISION | FOFX_PRESERVEFILEEXTENSIONS
    } else {
        flags
    };
    let operation = file_operation(flags)?;
    let target = item(dest)?;
    for path in paths {
        if moving && path.parent() == Some(dest) {
            continue;
        }
        let source = item(path)?;
        unsafe {
            if moving {
                win(operation.MoveItem(&source, &target, PCWSTR::null(), None))?;
            } else {
                win(operation.CopyItem(&source, &target, PCWSTR::null(), None))?;
            }
        }
    }
    perform(operation)
}

/// Caller must confirm the selection first. Reject remote/removable drives
/// and request an explicit Windows warning if the Recycle Bin is unavailable.
pub fn recycle(paths: &[PathBuf]) -> Outcome {
    validate_selection(paths)?;
    let _sta = Apartment::start()?;
    let operation = file_operation(interactive() | FOFX_RECYCLEONDELETE)?;
    let mut root = vec![0u16; 32768];
    for path in paths {
        unsafe {
            win(GetVolumePathNameW(
                &HSTRING::from(path.as_os_str()),
                &mut root,
            ))?;
            if GetDriveTypeW(PCWSTR(root.as_ptr())) != 3 {
                // DRIVE_FIXED
                return Err("Recycling is only available on a local fixed drive.".into());
            }
            win(operation.DeleteItem(&item(path)?, None))?;
        }
    }
    perform(operation)
}

// A real owner window is required for EmptyClipboard/SetClipboardData and
// for shell extension menu messages. Never subclass the app's UI thread.
struct WorkerWindow(HWND);
impl WorkerWindow {
    fn create() -> Outcome<Self> {
        unsafe {
            win(CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Lumen"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                app_window(),
                None,
                None,
                None,
            ))
            .map(Self)
        }
    }
}
impl Drop for WorkerWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

struct Clipboard {
    _owner: WorkerWindow,
}
impl Clipboard {
    fn acquire() -> Outcome<Self> {
        let window = WorkerWindow::create()?;
        for retry in 0..=5 {
            match unsafe { OpenClipboard(Some(window.0)) } {
                Ok(()) => return Ok(Self { _owner: window }),
                Err(e) if retry == 5 => return Err(e.to_string()),
                _ => std::thread::sleep(std::time::Duration::from_millis(12)),
            }
        }
        unreachable!()
    }

    fn read(&self, format: u32, cap: usize) -> Outcome<Vec<u8>> {
        unsafe {
            let mem = HGLOBAL(win(GetClipboardData(format))?.0);
            let bytes = GlobalSize(mem);
            if bytes == 0 || bytes > cap {
                return Err("Invalid or oversized file clipboard.".into());
            }
            let data = GlobalLock(mem).cast::<u8>();
            if data.is_null() {
                return Err("Windows could not read the clipboard.".into());
            }
            let copy = std::slice::from_raw_parts(data, bytes).to_vec();
            let _ = GlobalUnlock(mem);
            Ok(copy)
        }
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

// The clipboard owns a block only after SetClipboardData succeeds.
struct Block(HGLOBAL);
impl Block {
    fn new(bytes: &[u8]) -> Outcome<Self> {
        unsafe {
            let block = Self(win(GlobalAlloc(
                GMEM_MOVEABLE | GMEM_ZEROINIT,
                bytes.len(),
            ))?);
            let dst = GlobalLock(block.0).cast::<u8>();
            if dst.is_null() {
                return Err("Windows could not prepare the file clipboard.".into());
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
            let _ = GlobalUnlock(block.0);
            Ok(block)
        }
    }
    fn publish(self, format: u32) -> Outcome {
        unsafe {
            win(SetClipboardData(format, Some(HANDLE(self.0 .0))))?;
        }
        std::mem::forget(self);
        Ok(())
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalFree(Some(self.0));
        }
    }
}

const MAX_HDROP: usize = 64 * 1024 * 1024;
const MAX_CLIPBOARD_ITEMS: usize = 100_000;
const DROP_HEADER: usize = size_of::<DROPFILES>();
const FILES: u32 = CF_HDROP.0 as u32;

fn encode_files(paths: &[PathBuf]) -> Outcome<Vec<u8>> {
    if paths.len() > MAX_CLIPBOARD_ITEMS {
        return Err("The file clipboard supports up to 100,000 items at a time.".into());
    }
    validate_selection(paths)?;
    let mut data = vec![0; DROP_HEADER];
    data[..4].copy_from_slice(&(DROP_HEADER as u32).to_le_bytes());
    data[16] = 1; // DROPFILES.fWide
    for path in paths {
        for word in path.as_os_str().encode_wide().chain([0]) {
            data.extend_from_slice(&word.to_le_bytes());
        }
        if data.len() > MAX_HDROP - 2 {
            return Err("The selection is too large for the file clipboard.".into());
        }
    }
    data.extend_from_slice(&[0, 0]);
    Ok(data)
}

fn decode_files(data: &[u8]) -> Outcome<Vec<PathBuf>> {
    let invalid = "The clipboard does not contain a valid Windows file selection.";
    if data.len() < DROP_HEADER || data.len() > MAX_HDROP || data[16..20] == [0; 4] {
        return Err(invalid.into());
    }
    let start = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
    if start < DROP_HEADER || !start.is_multiple_of(2) || start >= data.len() {
        return Err(invalid.into());
    }
    let mut path = Vec::new();
    let mut paths = Vec::new();
    for &pair in data[start..].as_chunks::<2>().0 {
        let word = u16::from_le_bytes(pair);
        if word != 0 {
            if path.len() >= 32767 {
                return Err(invalid.into());
            }
            path.push(word);
        } else if path.is_empty() {
            validate_selection(&paths)?;
            return Ok(paths);
        } else {
            if paths.len() == MAX_CLIPBOARD_ITEMS {
                return Err("The clipboard contains more than 100,000 files.".into());
            }
            paths.push(PathBuf::from(OsString::from_wide(&path)));
            path.clear();
        }
    }
    Err(invalid.into()) // missing final list terminator
}

fn effect_format() -> Outcome<u32> {
    match unsafe { RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT) } {
        0 => Err("Windows file clipboard is unavailable.".into()),
        format => Ok(format),
    }
}

pub fn clipboard(paths: &[PathBuf], cut: bool) -> Outcome {
    let files = Block::new(&encode_files(paths)?)?;
    let format = effect_format()?;
    let action = if cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY
    };
    let effect = Block::new(&action.0.to_le_bytes())?;
    let _clipboard = Clipboard::acquire()?;
    unsafe { win(EmptyClipboard())? };
    files.publish(FILES)?;
    effect.publish(format)
}

pub fn paste(folder: &Path) -> Outcome {
    let (paths, moving, sequence) = {
        let clipboard = Clipboard::acquire()?;
        let files = clipboard
            .read(FILES, MAX_HDROP)
            .map_err(|_| "Copy or cut files before pasting here.".to_string())?;
        let moving = clipboard
            .read(effect_format()?, 1024)
            .ok()
            .is_some_and(|value| value.starts_with(&DROPEFFECT_MOVE.0.to_le_bytes()));
        (decode_files(&files)?, moving, unsafe {
            GetClipboardSequenceNumber()
        })
    };
    transfer(&paths, folder, moving)?;
    // Do not erase a different selection copied during a long operation.
    if moving && sequence != 0 {
        if let Ok(_clipboard) = Clipboard::acquire() {
            unsafe {
                if GetClipboardSequenceNumber() == sequence {
                    let _ = EmptyClipboard();
                }
            }
        }
    }
    Ok(())
}

struct Popup(HMENU);
impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

// Forward owner-drawn items and dynamically populated submenus to the Shell.
// The owner window is confined to the current STA, and is destroyed before
// the borrowed IContextMenu can go out of scope.
unsafe extern "system" fn menu_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    if matches!(
        message,
        WM_DRAWITEM | WM_MEASUREITEM | WM_INITMENUPOPUP | WM_MENUCHAR
    ) {
        let menu = &*(data as *const IContextMenu);
        if let Ok(handler) = menu.cast::<IContextMenu3>() {
            let mut result = LRESULT(0);
            if handler
                .HandleMenuMsg2(message, wp, lp, Some(&mut result))
                .is_ok()
            {
                return result;
            }
        } else if let Ok(handler) = menu.cast::<IContextMenu2>() {
            if handler.HandleMenuMsg(message, wp, lp).is_ok() {
                return LRESULT(0);
            }
        }
    }
    DefSubclassProc(hwnd, message, wp, lp)
}

fn menu_verb(menu: &IContextMenu, index: usize) -> String {
    let mut buf = [0u8; 128];
    unsafe {
        if menu
            .GetCommandString(
                index,
                GCS_VERBA,
                None,
                PSTR(buf.as_mut_ptr()),
                buf.len() as u32,
            )
            .is_err()
        {
            return String::new();
        }
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase()
}

pub fn context_menu(path: &Path) -> Outcome {
    let _sta = Apartment::start()?;
    let pidl = Pidl::parse(path)?;
    unsafe {
        let mut point = POINT::default();
        win(GetCursorPos(&mut point))?;
        let parent = app_window();
        let mut last = ptr::null_mut();
        let folder: IShellFolder = win(SHBindToParent(pidl.0, Some(&mut last)))?;
        let menu: IContextMenu =
            win(folder.GetUIObjectOf(parent.unwrap_or_default(), &[last], None))?;
        let owner = WorkerWindow::create()?;
        let popup = Popup(win(CreatePopupMenu())?);
        let callback = Some(menu_proc as unsafe extern "system" fn(_, _, _, _, _, _) -> _);
        win(SetWindowSubclass(owner.0, callback, 1, ptr::from_ref(&menu) as usize).ok())?;
        win(menu
            .QueryContextMenu(popup.0, 0, 1, 0x7fff, CMF_NORMAL | CMF_SYNCCASCADEMENU)
            .ok())?;
        let _ = ShowWindow(owner.0, SW_SHOWNOACTIVATE);
        let _ = SetForegroundWindow(owner.0);
        let command = TrackPopupMenuEx(
            popup.0,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
            point.x,
            point.y,
            owner.0,
            None,
        )
        .0;
        let _ = RemoveWindowSubclass(owner.0, callback, 1);
        if let Some(hwnd) = parent.filter(|_| GetForegroundWindow() == owner.0) {
            let _ = SetForegroundWindow(hwnd);
        }
        if !(1..=0x7fff).contains(&command) {
            return Ok(());
        }
        let index = (command - 1) as usize;
        // Cut/copy must outlive this worker thread. Delete always gets an
        // explicit confirmation even if Windows hides its own recycle prompt.
        match menu_verb(&menu, index).as_str() {
            "cut" => clipboard(&[path.to_owned()], true),
            "copy" => clipboard(&[path.to_owned()], false),
            "delete" => {
                let prompt = HSTRING::from(format!(
                    "Move this item to the Recycle Bin?\n\n{}",
                    path.display()
                ));
                if MessageBoxW(
                    parent,
                    &prompt,
                    w!("Lumen"),
                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                ) == IDYES
                {
                    recycle(&[path.to_owned()])?;
                }
                Ok(())
            }
            _ => win(menu.InvokeCommand(&CMINVOKECOMMANDINFO {
                cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                fMask: SEE_MASK_NOASYNC,
                hwnd: parent.unwrap_or_default(),
                lpVerb: PCSTR(index as *const u8),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_must_be_single_legal_windows_components() {
        for invalid in [
            "",
            ".",
            "..",
            r"..\other",
            "a/b",
            r"D:\foo",
            "a:b",
            "x ",
            "x.",
            "a\0b",
            "file*name",
            "what?",
            "CON",
            "nul.txt",
            "prn .log",
            "COM1.dat",
            "lpt²",
        ] {
            assert!(validate_name(invalid).is_err(), "{invalid}");
        }
        for valid in [
            ".gitignore",
            "folder name",
            "Café 🌏",
            "COM10",
            "auxiliary.prn",
        ] {
            assert!(validate_name(valid).is_ok(), "{valid}");
        }
        assert!(validate_name(&"x".repeat(256)).is_err());
    }

    #[test]
    fn roots_devices_and_overlapping_selections_are_rejected() {
        for invalid in [
            r"C:\",
            r"\\server\share",
            r"C:\A\..",
            r"C:\A\.",
            r"\\.\PhysicalDrive0",
            r"C:\A:stream",
            r"a.txt",
            r"C:file",
        ] {
            assert!(check_path(Path::new(invalid), false).is_err(), "{invalid}");
        }
        assert!(check_path(Path::new(r"C:\"), true).is_ok());
        assert!(validate_selection(&[r"D:\a".into(), r"D:\a\b\c".into()]).is_err());
        assert!(validate_selection(&[r"D:\a".into(), r"D:\a".into()]).is_err());
        assert!(validate_selection(&[]).is_err());
    }

    #[test]
    fn explorer_clipboard_round_trip_and_truncation() {
        // Serialization only. Tests never replace the user's clipboard.
        let files: Vec<PathBuf> = vec![
            r"C:\testing\东京 🐙.png".into(),
            r"\\host\share\path with spaces".into(),
        ];
        let payload = encode_files(&files).unwrap();
        assert_eq!(decode_files(&payload).unwrap(), files);
        for len in 0..payload.len() {
            assert!(decode_files(&payload[..len]).is_err());
        }
        for offset in [0u32, 19, 21, u32::MAX] {
            let mut bad = payload.clone();
            bad[..4].copy_from_slice(&offset.to_le_bytes());
            assert!(decode_files(&bad).is_err());
        }
    }

    #[test]
    fn windows_shell_decodes_our_unicode_files() {
        let paths = [
            PathBuf::from(r"C:\A (sample).txt"),
            PathBuf::from(r"D:\東京 🦊.png"),
        ];
        let mem = Block::new(&encode_files(&paths).unwrap()).unwrap();
        let drop = HDROP(mem.0 .0);
        unsafe {
            assert_eq!(DragQueryFileW(drop, u32::MAX, None), paths.len() as u32);
            for (index, path) in paths.iter().enumerate() {
                let mut buf = [0u16; 256];
                let len = DragQueryFileW(drop, index as u32, Some(&mut buf));
                assert_eq!(OsString::from_wide(&buf[..len as usize]), path.as_os_str());
            }
        }
    }

    #[test]
    fn local_folder_rename_copy_and_move() {
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("lumen-test-{}-{nonce}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let a = root.join("original.txt");
        let b = root.join("occupied.txt");
        let renamed = root.join("東京.txt");
        let dest = root.join("Destination");
        let moved = root.join("Moved");
        new_text(&root, "original.txt").unwrap();
        fs::write(&a, b"source").unwrap();
        assert!(new_text(&root, "original.txt").is_err());
        assert!(new_text(&root, r"..\other.txt").is_err());
        fs::write(&b, b"keep").unwrap();
        {
            let _sta = Apartment::start().unwrap();
            let drag = drag_data(&[a.clone(), b.clone()]).unwrap();
            // Reconstitute a native shell item array, without starting a
            // gesture, clipboard exchange or real drop.
            unsafe {
                let items: IShellItemArray = SHCreateShellItemArrayFromDataObject(&drag).unwrap();
                assert_eq!(items.GetCount().unwrap(), 2);
            }
        }
        assert!(rename(&a, "occupied.txt").is_err());
        assert_eq!(fs::read(&b).unwrap(), b"keep");
        rename(&a, "東京.txt").unwrap();
        new_folder(&root, "Destination").unwrap();
        assert!(new_folder(&root, "Destination").is_err());
        new_folder(&root, "Moved").unwrap();
        // Exercise the native transfer engine without altering Windows undo
        // history or displaying modal dialogs in the test environment.
        let flags = FOF_SILENT | FOF_NOERRORUI | FOFX_EARLYFAILURE;
        transfer_with(std::slice::from_ref(&renamed), &dest, false, flags).unwrap();
        assert_eq!(fs::read(&renamed).unwrap(), b"source");
        let copied = dest.join("東京.txt");
        assert_eq!(fs::read(&copied).unwrap(), b"source");
        transfer_with(std::slice::from_ref(&copied), &moved, true, flags).unwrap();
        assert!(!copied.exists());
        let final_file = moved.join("東京.txt");
        assert_eq!(fs::read(&final_file).unwrap(), b"source");
        // Only remove known fixtures created above, never recursively.
        for path in [renamed, b, final_file] {
            fs::remove_file(path).unwrap();
        }
        for folder in [moved, dest, root] {
            fs::remove_dir(folder).unwrap();
        }
    }
}
