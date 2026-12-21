use notify::Watcher;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::{BTreeSet, HashSet, VecDeque},
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering as Mem},
        mpsc, Arc,
    },
    time::{Duration, Instant, SystemTime},
};
use windows::{
    core::HSTRING,
    Win32::{Storage::FileSystem::*, System::Com::CoTaskMemFree, UI::Shell::*},
};

pub fn home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\"))
}
pub fn places() -> Vec<(&'static str, PathBuf)> {
    [
        ("Home", FOLDERID_Profile),
        ("Desktop", FOLDERID_Desktop),
        ("Downloads", FOLDERID_Downloads),
        ("Documents", FOLDERID_Documents),
        ("Pictures", FOLDERID_Pictures),
        ("Music", FOLDERID_Music),
        ("Videos", FOLDERID_Videos),
    ]
    .into_iter()
    .filter_map(|(name, id)| unsafe {
        let p = SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let path = PathBuf::from(
            <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(p.as_wide()),
        );
        CoTaskMemFree(Some(p.0.cast()));
        Some((name, path))
    })
    .collect()
}
pub fn drives() -> Vec<(PathBuf, Option<(u64, u64)>)> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|n| mask & (1 << n) != 0)
        .map(|n| {
            let p = format!("{}:\\", (65u8 + n) as char);
            let h = HSTRING::from(&p);
            let (mut avail, mut total) = (0, 0);
            let data = unsafe {
                (GetDriveTypeW(&h) == 3
                    && GetDiskFreeSpaceExW(&h, Some(&mut avail), Some(&mut total), None).is_ok()
                    && total > 0)
                    .then_some((avail, total))
            };
            (PathBuf::from(p), data)
        })
        .collect()
}
pub fn basename(p: &Path) -> String {
    p.file_name()
        .unwrap_or(p.as_os_str())
        .to_string_lossy()
        .into_owned()
}
pub fn size(b: u64) -> String {
    if b < 1024 {
        return format!("{b} B");
    }
    let mut v = b as f64;
    for u in ["KB", "MB", "GB", "TB", "PB", "EB"] {
        v /= 1024.;
        if v < 1024. {
            return format!("{v:.1} {u}");
        }
    }
    b.to_string()
}
pub fn date(d: SystemTime) -> String {
    let t: chrono::DateTime<chrono::Local> = d.into();
    t.format("%d %b %Y  %H:%M").to_string()
}
#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub lower: String,
    pub ext: String,
    pub folder: bool,
    pub len: u64,
    pub modified: SystemTime,
    pub attrs: u32,
}
impl Entry {
    pub fn from(path: PathBuf, meta: fs::Metadata) -> Self {
        let name = basename(&path);
        Self::named(path, name, meta)
    }
    fn named(path: PathBuf, name: String, meta: fs::Metadata) -> Self {
        let folder = meta.is_dir();
        let lower = name.to_lowercase();
        let ext = if folder {
            String::new()
        } else {
            lower
                .rsplit_once('.')
                .filter(|(stem, _)| !stem.is_empty())
                .map_or_else(String::new, |(_, suffix)| suffix.to_owned())
        };
        Self {
            lower,
            ext,
            path,
            name,
            folder,
            len: meta.len(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            attrs: meta.file_attributes(),
        }
    }
    fn storage(&self) -> usize {
        self.path.capacity() + self.name.capacity() + self.lower.capacity() + self.ext.capacity()
    }
    pub fn kind(&self) -> &'static str {
        if self.folder {
            return "Folder";
        }
        match self.ext.as_str() {
            "stl" | "3mf" | "obj" | "step" | "stp" | "dwg" | "dxf" | "gltf" | "glb" | "blend" => {
                "Model"
            }
            "jpg" | "jpeg" | "png" | "gif" | "avif" | "webp" | "bmp" | "tif" | "tiff" | "heic"
            | "heif" | "ico" | "svg" | "dng" | "raw" | "cr2" | "nef" | "arw" | "jxl" | "tga" => {
                "Image"
            }
            "doc" | "docx" | "rtf" | "odt" | "pptx" | "ppt" | "odp" | "pdf" => "Document",
            "xlsx" | "xls" | "ods" | "csv" | "tsv" => "Sheet",
            "txt" | "log" | "md" | "ini" | "toml" | "yml" | "yaml" | "json" | "xml" | "rst" => {
                "Text"
            }
            "rs" | "py" | "ts" | "js" | "jsx" | "tsx" | "go" | "cs" | "css" | "html" | "cpp"
            | "c" | "h" | "php" | "sh" | "ps1" | "sql" | "swift" | "java" => "Code",
            "mov" | "mp4" | "avi" | "mkv" | "webm" | "wmv" | "m4v" => "Video",
            "flac" | "aac" | "mp3" | "wav" | "m4a" | "ogg" => "Audio",
            "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" => "Archive",
            "exe" | "msi" | "bat" | "cmd" => "Application",
            "lnk" | "url" => "Shortcut",
            _ => "File",
        }
    }
    pub fn offline(&self) -> bool {
        self.attrs & (0x1000 | 0x40000 | 0x400000) != 0
    }
    pub fn hidden(&self) -> bool {
        self.attrs & 6 != 0
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Name,
    Type,
    Size,
    Modified,
}
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while let (Some(x), Some(y)) = (a.first(), b.first()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let i = a.iter().take_while(|v| v.is_ascii_digit()).count();
            let j = b.iter().take_while(|v| v.is_ascii_digit()).count();
            let x = &a[a[..i].iter().take_while(|&&c| c == b'0').count()..i];
            let y = &b[b[..j].iter().take_while(|&&c| c == b'0').count()..j];
            let c = x.len().cmp(&y.len()).then(x.cmp(y)).then(i.cmp(&j));
            if c != Ordering::Equal {
                return c;
            }
            a = &a[i..];
            b = &b[j..];
        } else {
            if x != y {
                return x.cmp(y);
            }
            a = &a[1..];
            b = &b[1..];
        }
    }
    a.len().cmp(&b.len())
}
fn order(items: &mut [Entry], sort: Sort, desc: bool) {
    items.sort_unstable_by(|a, b| {
        b.folder.cmp(&a.folder).then_with(|| {
            let v = match sort {
                Sort::Name => Ordering::Equal,
                Sort::Size => a.len.cmp(&b.len),
                Sort::Type => a.ext.cmp(&b.ext),
                Sort::Modified => a.modified.cmp(&b.modified),
            }
            .then_with(|| natural(&a.lower, &b.lower))
            .then_with(|| a.path.cmp(&b.path));
            if desc {
                v.reverse()
            } else {
                v
            }
        })
    })
}
// Parse filters once per query. A scan only requests directory metadata,
// never contents, thumbnails or file associations.
enum Term<'a> {
    Ext(&'a str),
    Kind(&'a str),
    Size { greater: bool, limit: u64 },
    Contains(&'a str),
    Never,
}
impl<'a> Term<'a> {
    fn parse(q: &'a str) -> Self {
        if let Some(ext) = q.strip_prefix("ext:").or_else(|| q.strip_prefix("*.")) {
            return Self::Ext(ext.trim_start_matches('.'));
        }
        if let Some(kind) = q.strip_prefix("kind:") {
            return Self::Kind(kind);
        }
        if let Some(x) = q.strip_prefix("size:") {
            if let Some(rest) = x.strip_prefix(['>', '<']) {
                let digits = rest.trim_end_matches(|c: char| c.is_alphabetic());
                let unit = match &rest[digits.len()..] {
                    "kb" | "k" => 1024,
                    "mb" | "m" => 1024 * 1024,
                    "gb" | "g" => 1024 * 1024 * 1024,
                    "b" | "" => 1,
                    _ => return Self::Never,
                };
                if let Ok(n) = digits.parse::<u64>() {
                    return Self::Size {
                        greater: x.starts_with('>'),
                        limit: n.saturating_mul(unit),
                    };
                }
            }
        }
        Self::Contains(q.trim_matches('*'))
    }
    fn accepts(&self, e: &Entry) -> bool {
        match *self {
            Self::Ext(s) => !e.folder && e.ext == s,
            Self::Kind(s) => e.kind().eq_ignore_ascii_case(s),
            Self::Size { greater, limit } => {
                !e.folder
                    && if greater {
                        e.len > limit
                    } else {
                        e.len < limit
                    }
            }
            Self::Contains(s) => e.lower.contains(s),
            Self::Never => false,
        }
    }
}

const MAX_HITS: usize = 50_000;
const MAX_SAVED: usize = 4;
const SAVED_BYTES: usize = 16 * 1024 * 1024;
const INDEX_BYTES: usize = 8 * 1024 * 1024;
const EXPIRES: Duration = Duration::from_secs(15);

#[derive(Default)]
struct Results {
    items: Vec<Entry>,
    error: Option<String>,
    skipped: usize,
    limited: bool,
    heap: usize,
    index: Option<Vec<Entry>>,
}

fn scan(
    request: &Request,
    cancel: &AtomicBool,
    mut publish: impl FnMut(Vec<Entry>),
    previous: Option<&[Entry]>,
    index: bool,
) -> Results {
    let path = request.path.as_path();
    let q = request.query.trim().to_lowercase();
    let terms: Vec<_> = q.split_whitespace().map(Term::parse).collect();
    let recursive = !terms.is_empty();
    let mut out = Results::default();
    let accepts = |e: &Entry| terms.iter().all(|t| t.accepts(e));
    if let Some(entries) = previous {
        for e in entries {
            if cancel.load(Mem::Relaxed) {
                break;
            }
            if accepts(e) {
                let hit = e.clone();
                out.heap += hit.storage();
                out.items.push(hit);
                if out.items.len() >= MAX_HITS {
                    out.limited = true;
                    break;
                }
            }
        }
        return out;
    }
    // A small, complete recursive search can answer future queries from
    // the metadata it already traversed. Never walk a subtree in anticipation.
    out.index = (index && recursive).then(Vec::new);
    let mut index_heap = 0usize;
    let mut stack = vec![path.to_owned()];
    let started = Instant::now();
    let mut sent = false;
    while let Some(folder) = stack.pop() {
        if cancel.load(Mem::Relaxed) {
            return out;
        }
        let read = match fs::read_dir(&folder) {
            Ok(d) => d,
            Err(e) => {
                if folder == path {
                    out.error = Some(e.to_string());
                } else {
                    out.skipped += 1;
                }
                continue;
            }
        };
        for x in read {
            if cancel.load(Mem::Relaxed) {
                return out;
            }
            // DirEntry::metadata uses the existing WIN32_FIND_DATA record on
            // Windows. fs::metadata(path) here would open every file again.
            let Ok((file, m)) = x.and_then(|x| x.metadata().map(|m| (x, m))) else {
                out.skipped += 1;
                continue;
            };
            let attrs = m.file_attributes();
            if !request.hidden
                && attrs & 6 != 0
                && !request.direct.as_ref().is_some_and(|p| file.path() == *p)
            {
                continue;
            }
            let file_name = file.file_name();
            let full = folder.join(&file_name);
            if recursive && m.is_dir() && attrs & (0x400 | 0x1000 | 0x40000 | 0x400000) == 0 {
                stack.push(full.clone())
            }
            let name = file_name
                .into_string()
                .unwrap_or_else(|s| s.to_string_lossy().into_owned());
            let entry = Entry::named(full, name, m);
            let hit = !recursive || accepts(&entry);
            if let Some(index) = out.index.as_mut() {
                index_heap += entry.storage();
                if index_heap + index.capacity().max(index.len() + 1) * size_of::<Entry>()
                    > INDEX_BYTES
                {
                    out.index = None;
                } else if hit {
                    index.push(entry.clone());
                } else {
                    index.push(entry);
                    continue;
                }
            }
            if !hit {
                continue;
            }
            out.heap += entry.storage();
            out.items.push(entry);
            if recursive && out.items.len() >= MAX_HITS {
                out.limited = true;
                return out;
            }
            // Only a bounded provisional slice crosses the channel. The
            // worker retains ownership of the full list for its final sort.
            if !sent
                && out.items.len().is_multiple_of(32)
                && started.elapsed() > Duration::from_millis(85)
            {
                publish(out.items[..out.items.len().min(512)].to_vec());
                sent = true;
            }
        }
    }
    out
}

#[derive(Clone, PartialEq, Eq)]
struct Request {
    path: PathBuf,
    query: String,
    hidden: bool,
    // Only an explicitly opened hidden file can appear in this listing.
    // It has a separate cache key so navigating back respects the filter.
    direct: Option<PathBuf>,
}

// notify wakes the UI without idle polling. The kernel signal separately
// closes the callback race when navigating back immediately after a write.
// Only the owning worker opens these handles. The UI never waits for I/O.
struct Signal(isize);
impl Signal {
    fn open(path: &Path, recursive: bool) -> Option<Self> {
        // Windows cancels a pending change notification when the thread that
        // armed it exits. Directory workers are short lived, so arm watches
        // on a single sleeping owner thread instead. Never block the UI.
        type Registration = (PathBuf, bool, mpsc::Sender<Option<Signal>>);
        static OWNER: std::sync::OnceLock<Option<mpsc::Sender<Registration>>> =
            std::sync::OnceLock::new();
        let owner = OWNER
            .get_or_init(|| {
                let (tx, rx) = mpsc::channel::<Registration>();
                std::thread::Builder::new()
                    .name("Lumen metadata watches".into())
                    .spawn(move || {
                        for (dir, recursive, reply) in rx {
                            let _ = reply.send(Self::arm(&dir, recursive));
                        }
                    })
                    .ok()?;
                Some(tx)
            })
            .as_ref()?;
        let (tx, rx) = mpsc::channel();
        owner.send((path.to_path_buf(), recursive, tx)).ok()?;
        rx.recv_timeout(Duration::from_millis(250)).ok().flatten()
    }
    fn arm(path: &Path, recursive: bool) -> Option<Self> {
        let mask = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE
            | FILE_NOTIFY_CHANGE_ATTRIBUTES
            | FILE_NOTIFY_CHANGE_CREATION
            | FILE_NOTIFY_CHANGE_SECURITY;
        let handle =
            unsafe { FindFirstChangeNotificationW(&HSTRING::from(path), recursive, mask) }.ok()?;
        Some(Self(handle.0 as isize))
    }
    fn unchanged(&self) -> bool {
        use windows::Win32::{
            Foundation::{HANDLE, WAIT_TIMEOUT},
            System::Threading::WaitForSingleObject,
        };
        unsafe { WaitForSingleObject(HANDLE(self.0 as *mut _), 0) == WAIT_TIMEOUT }
    }
}
impl Drop for Signal {
    fn drop(&mut self) {
        use windows::Win32::Foundation::HANDLE;
        unsafe {
            let _ = FindCloseChangeNotification(HANDLE(self.0 as *mut _));
        }
    }
}
struct Monitor {
    _watch: notify::RecommendedWatcher,
    changed: Arc<AtomicBool>,
    signal: Option<Signal>,
}
impl Monitor {
    fn open(request: &Request, ctx: &egui::Context) -> Option<Arc<Self>> {
        let root = request.path.clone();
        if !crate::preview::is_local(&root) {
            return None;
        }
        let attrs = root.symlink_metadata().ok()?.file_attributes();
        if attrs & (0x400 | 0x1000 | 0x40000 | 0x400000) != 0 {
            return None;
        }
        let recursive = !request.query.is_empty();
        let signal = Signal::open(&root, recursive);
        let changed = Arc::new(AtomicBool::new(false));
        let flag = changed.clone();
        let ctx = ctx.clone();
        let mut watcher = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            if !matches!(e, Ok(v) if v.kind.is_access()) && !flag.swap(true, Mem::AcqRel) {
                ctx.request_repaint();
            }
        })
        .ok()?;
        let mode = if recursive {
            notify::RecursiveMode::Recursive
        } else {
            notify::RecursiveMode::NonRecursive
        };
        watcher.watch(&root, mode).ok()?;
        Some(Arc::new(Self {
            _watch: watcher,
            changed,
            signal,
        }))
    }
    fn current(&self) -> bool {
        !self.changed.load(Mem::Acquire) && self.signal.as_ref().is_some_and(Signal::unchanged)
    }
}

struct Stamp {
    request: Request,
    monitor: Option<Arc<Monitor>>,
    created: Instant,
}
impl Stamp {
    fn current(&self) -> bool {
        self.created.elapsed() < EXPIRES && self.monitor.as_ref().is_some_and(|m| m.current())
    }
}
struct Saved {
    stamp: Arc<Stamp>,
    items: Vec<Entry>,
    sort: Sort,
    desc: bool,
    bytes: usize,
}
struct SearchIndex {
    stamp: Arc<Stamp>,
    entries: Arc<Vec<Entry>>,
}
struct Finished {
    results: Results,
    stamp: Arc<Stamp>,
    sort: Sort,
    desc: bool,
}
enum Update {
    Sample(Vec<Entry>),
    Complete(Box<Finished>),
}
struct Task {
    rx: mpsc::Receiver<Update>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Task {
    fn drop(&mut self) {
        self.cancel.store(true, Mem::Relaxed)
    }
}
pub struct Pane {
    pub id: u64,
    pub path: PathBuf,
    pub query: String,
    pub address: String,
    pub editing: bool,
    pub focus_address: bool,
    pub focus_search: bool,
    pub debounce: Option<Instant>,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    pub selected: BTreeSet<usize>,
    pub current: Option<usize>,
    anchor: Option<usize>,
    pub items: Vec<Entry>,
    pub sort: Sort,
    pub desc: bool,
    pub grid: bool,
    pub error: Option<String>,
    pub warning: String,
    pub scroll: bool,
    pub columns: usize,
    pub reset_scroll: bool,
    task: Option<Task>,
    pub wanted: Vec<PathBuf>,
    previous: Option<PathBuf>,
    pub fresh: bool,
    pub immediate: bool,
    active: Option<Arc<Stamp>>,
    saved: VecDeque<Saved>,
    bytes: usize,
    index: Option<SearchIndex>,
    refresh: Option<Instant>,
}
impl Pane {
    pub fn new(path: PathBuf, grid: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Mem::Relaxed),
            address: path.display().to_string(),
            path,
            query: String::new(),
            editing: false,
            focus_address: false,
            focus_search: false,
            debounce: None,
            back: vec![],
            forward: vec![],
            selected: BTreeSet::new(),
            current: None,
            anchor: None,
            items: vec![],
            sort: Sort::Name,
            desc: false,
            grid,
            error: None,
            warning: String::new(),
            scroll: false,
            columns: 1,
            reset_scroll: true,
            task: None,
            wanted: vec![],
            previous: None,
            fresh: true,
            immediate: false,
            active: None,
            saved: VecDeque::new(),
            bytes: 0,
            index: None,
            refresh: None,
        }
    }
    pub fn loading(&self) -> bool {
        self.task.is_some() || self.debounce.is_some()
    }
    pub fn entry(&self) -> Option<&Entry> {
        self.current.and_then(|i| self.items.get(i))
    }
    /// Natural sort only differs from plain prefix order after the first
    /// digit. Narrow each sorted group by the safe part before testing digits.
    pub fn find_prefix(&self, lower: &str) -> Option<usize> {
        let prefix = lower.as_bytes();
        let n = prefix
            .iter()
            .position(u8::is_ascii_digit)
            .unwrap_or(prefix.len());
        if self.sort != Sort::Name || self.loading() || n == 0 {
            return self.items.iter().position(|e| e.lower.starts_with(lower));
        }
        let folders = self.items.partition_point(|e| e.folder);
        for (offset, entries) in [
            (0, &self.items[..folders]),
            (folders, &self.items[folders..]),
        ] {
            let first = entries.partition_point(|e| {
                let name = e.lower.as_bytes();
                let cmp = name[..n.min(name.len())].cmp(&prefix[..n]);
                if self.desc {
                    cmp.is_gt()
                } else {
                    cmp.is_lt()
                }
            });
            if let Some(index) = entries[first..]
                .iter()
                .take_while(|e| e.lower.as_bytes().starts_with(&prefix[..n]))
                .position(|e| e.lower.starts_with(lower))
            {
                return Some(offset + first + index);
            }
        }
        None
    }
    pub fn paths(&self) -> Vec<PathBuf> {
        self.selected
            .iter()
            .filter_map(|&i| self.items.get(i).map(|e| e.path.clone()))
            .collect()
    }
    pub fn go(&mut self, path: PathBuf) {
        if self.path != path {
            self.back.push(self.path.clone());
            self.forward.clear();
        }
        self.change(path)
    }
    fn change(&mut self, path: PathBuf) {
        self.wanted.clear();
        self.previous = None;
        if self.path.parent() == Some(path.as_path()) {
            self.wanted.push(self.path.clone())
        }
        self.path = path;
        self.address = self.path.display().to_string();
        self.editing = false;
        self.clear_query();
    }
    pub fn history(&mut self, back: bool) {
        if back && !self.query.is_empty() {
            self.clear_query();
            return;
        }
        if let Some(p) = if back {
            self.back.pop()
        } else {
            self.forward.pop()
        } {
            if back {
                self.forward.push(self.path.clone())
            } else {
                self.back.push(self.path.clone())
            }
            self.change(p)
        }
    }
    // Move the completed vector out of the active pane. Never save a partial
    // listing, selection indices, a pending command or a stale snapshot.
    fn put_away(&mut self) {
        self.task = None;
        self.refresh = None;
        self.immediate = false;
        self.debounce = None;
        self.clear_selection();
        self.reset_scroll = true;
        self.saved.retain(|s| s.stamp.current());
        if let Some(stamp) = self.active.take() {
            if stamp.current()
                && self.bytes <= SAVED_BYTES
                && self.error.is_none()
                && self.warning.is_empty()
            {
                let key = &stamp.request;
                self.saved.retain(|s| s.stamp.request != *key);
                let mut used = self.saved.iter().map(|s| s.bytes).sum::<usize>();
                while self.saved.len() >= MAX_SAVED || used + self.bytes > SAVED_BYTES {
                    let Some(old) = self.saved.pop_front() else {
                        break;
                    };
                    used -= old.bytes;
                }
                self.saved.push_back(Saved {
                    stamp,
                    items: std::mem::take(&mut self.items),
                    sort: self.sort,
                    desc: self.desc,
                    bytes: self.bytes,
                });
            }
        }
        self.items.clear();
        self.error = None;
        self.warning.clear();
        self.bytes = 0;
    }
    pub fn clear_query(&mut self) {
        self.put_away();
        self.query.clear();
        self.fresh = true;
    }
    pub fn search(&mut self) {
        self.put_away();
        self.wanted.clear();
        self.previous = None;
        let q = self.query.trim().to_lowercase();
        let ready = q.is_empty()
            || self.saved.iter().any(|s| {
                let key = &s.stamp.request;
                key.path == self.path && key.query == q
            })
            || self
                .index
                .as_ref()
                .is_some_and(|v| v.stamp.request.path == self.path && v.stamp.current());
        self.fresh = ready;
        if !ready {
            // Only debounce actual disk traversal, never a cached result.
            self.debounce = Some(Instant::now() + Duration::from_millis(80));
        }
    }
    pub fn reload(&mut self) {
        self.immediate = false;
        if !self.items.is_empty() {
            self.wanted = self.paths();
            self.previous = self.entry().map(|e| e.path.clone());
        }
        self.task = None;
        self.active = None;
        self.index = None;
        self.saved.clear();
        self.refresh = None;
        self.fresh = true;
        self.debounce = None;
    }
    pub fn stop(&mut self) {
        self.task = None;
        self.debounce = None;
        self.fresh = false;
        self.warning = "Search stopped".into();
    }
    fn start(&mut self, ctx: &egui::Context, hidden: bool) {
        self.fresh = false;
        self.debounce = None;
        self.error = None;
        self.warning.clear();
        let request = Request {
            path: self.path.clone(),
            query: self.query.trim().to_lowercase(),
            hidden,
            direct: if self.immediate && !hidden && self.query.is_empty() {
                self.entry().filter(|e| e.hidden()).map(|e| e.path.clone())
            } else {
                None
            },
        };
        let immediate = std::mem::take(&mut self.immediate);
        if !immediate {
            self.clear_selection();
            self.items.clear();
        }
        if let Some(i) = self.saved.iter().position(|s| s.stamp.request == request) {
            let s = self.saved.remove(i).unwrap();
            if s.stamp.current() && !immediate {
                self.active = Some(s.stamp);
                self.items = s.items;
                self.bytes = s.bytes;
                self.finish_order(s.sort, s.desc);
                return;
            }
        }
        let mut reuse = None;
        if !request.query.is_empty() {
            if let Some(index) = &self.index {
                let root = &index.stamp.request;
                if root.path == request.path
                    && root.hidden == request.hidden
                    && index.stamp.current()
                {
                    reuse = Some((index.stamp.clone(), index.entries.clone()));
                } else {
                    self.index = None;
                }
            }
        }
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.task = Some(Task {
            rx,
            cancel: cancel.clone(),
        });
        let context = ctx.clone();
        let (sort, desc) = (self.sort, self.desc);
        std::thread::spawn(move || {
            if cancel.load(Mem::Relaxed) {
                return;
            }
            let (monitor, created, previous) = match reuse {
                Some((stamp, entries)) if stamp.current() => {
                    (stamp.monitor.clone(), stamp.created, Some(entries))
                }
                _ => (Monitor::open(&request, &context), Instant::now(), None),
            };
            let build_index = previous.is_none() && monitor.as_ref().is_some_and(|m| m.current());
            let mut results = scan(
                &request,
                &cancel,
                |batch| {
                    if !immediate && tx.send(Update::Sample(batch)).is_ok() {
                        context.request_repaint();
                    }
                },
                previous.as_deref().map(Vec::as_slice),
                build_index,
            );
            if cancel.load(Mem::Relaxed) {
                return;
            }
            order(&mut results.items, sort, desc);
            let stamp = Arc::new(Stamp {
                request,
                monitor,
                created,
            });
            if tx
                .send(Update::Complete(Box::new(Finished {
                    results,
                    stamp,
                    sort,
                    desc,
                })))
                .is_ok()
            {
                context.request_repaint();
            }
        });
    }
    pub fn poll(&mut self, ctx: &egui::Context, hidden: bool) {
        if let Some(active) = self.active.as_ref() {
            if active.request.hidden != hidden {
                self.reload();
            } else if self.refresh.is_none()
                && self.query.is_empty()
                && active
                    .monitor
                    .as_ref()
                    .is_some_and(|m| m.changed.load(Mem::Acquire))
            {
                self.refresh = Some(Instant::now() + Duration::from_millis(110));
            }
        }
        if let Some(t) = self.refresh {
            if Instant::now() >= t {
                self.reload()
            } else {
                ctx.request_repaint_after(t.saturating_duration_since(Instant::now()))
            }
        }
        if let Some(t) = self.debounce {
            if Instant::now() >= t {
                self.fresh = true
            } else {
                ctx.request_repaint_after(t.saturating_duration_since(Instant::now()))
            }
        }
        if self.fresh {
            self.start(ctx, hidden)
        }
        while let Some(task) = self.task.as_ref() {
            match task.rx.try_recv() {
                Ok(Update::Sample(part)) => self.items = part,
                Ok(Update::Complete(done)) => {
                    self.task = None;
                    let Finished {
                        mut results,
                        stamp,
                        sort,
                        desc,
                    } = *done;
                    let key = &stamp.request;
                    if key.hidden != hidden
                        || key.path != self.path
                        || key.query != self.query.trim().to_lowercase()
                    {
                        self.reload();
                        ctx.request_repaint();
                        break;
                    }
                    self.error = results.error;
                    if results.limited {
                        self.warning = "First 50,000 matches".into()
                    }
                    if results.skipped > 0 {
                        self.warning
                            .push_str(&format!("  {} inaccessible", results.skipped))
                    }
                    self.bytes = results.heap + results.items.capacity() * size_of::<Entry>();
                    if !self.selected.is_empty() {
                        self.wanted = self.paths();
                        self.previous = self.entry().map(|e| e.path.clone())
                    }
                    self.items = results.items;
                    if self.error.is_none() && self.warning.is_empty() && stamp.current() {
                        if let Some(index) = results.index.take() {
                            self.index = Some(SearchIndex {
                                stamp: stamp.clone(),
                                entries: Arc::new(index),
                            });
                        }
                    }
                    if stamp
                        .monitor
                        .as_ref()
                        .is_some_and(|m| m.changed.load(Mem::Acquire))
                    {
                        ctx.request_repaint();
                    }
                    self.active = Some(stamp);
                    self.finish_order(sort, desc);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.task = None;
                    self.error = Some("Folder task interrupted".into())
                }
            }
        }
    }
    fn finish_order(&mut self, sort: Sort, desc: bool) {
        if sort != self.sort {
            self.resort();
            return;
        }
        if desc != self.desc {
            self.reverse_groups();
        }
        self.restore_selection();
    }
    fn reverse_groups(&mut self) {
        let folders = self.items.partition_point(|e| e.folder);
        let (a, b) = self.items.split_at_mut(folders);
        a.reverse();
        b.reverse();
    }
    fn resort(&mut self) {
        order(&mut self.items, self.sort, self.desc);
        self.restore_selection();
    }
    fn restore_selection(&mut self) {
        self.clear_selection();
        if self.wanted.len() == 1 {
            let path = self.wanted.pop().unwrap();
            let name = basename(&path).to_lowercase();
            // Fast for a parent navigation in a large directory. Fall back
            // for equal names from different paths in recursive results.
            let index = self
                .find_prefix(&name)
                .filter(|&i| self.items[i].path == path)
                .or_else(|| self.items.iter().position(|e| e.path == path));
            if let Some(i) = index {
                self.select(i, false, false);
                self.scroll = true;
            }
        } else if !self.wanted.is_empty() {
            let wanted: HashSet<_> = std::mem::take(&mut self.wanted).into_iter().collect();
            for (i, e) in self.items.iter().enumerate() {
                if wanted.contains(&e.path) {
                    self.selected.insert(i);
                    if self.previous.as_ref() == Some(&e.path) {
                        self.current = Some(i)
                    }
                }
            }
            self.current = self.current.or_else(|| self.selected.first().copied());
            self.anchor = self.current;
            self.scroll = self.current.is_some();
        }
        self.previous = None;
    }
    pub fn sort_by(&mut self, sort: Sort) {
        if sort == self.sort && self.active.is_some() {
            self.desc = !self.desc;
            let n = self.items.len();
            let boundary = self.items.partition_point(|e| e.folder);
            let remap = |i: usize| {
                if i < boundary {
                    boundary - 1 - i
                } else {
                    n - 1 - i + boundary
                }
            };
            self.reverse_groups();
            self.current = self.current.map(remap);
            self.anchor = self.anchor.map(remap);
            self.selected = self.selected.iter().copied().map(remap).collect();
            self.scroll = self.current.is_some();
            return;
        }
        self.wanted = self.paths();
        self.previous = self.entry().map(|e| e.path.clone());
        self.desc = if sort == self.sort {
            !self.desc
        } else {
            matches!(sort, Sort::Modified | Sort::Size)
        };
        self.sort = sort;
        self.resort()
    }
    pub fn clear_selection(&mut self) {
        self.current = None;
        self.anchor = None;
        self.selected.clear()
    }
    pub fn select(&mut self, i: usize, ctrl: bool, shift: bool) {
        if i >= self.items.len() {
            return;
        }
        if !ctrl {
            self.selected.clear()
        }
        if shift {
            let a = *self.anchor.get_or_insert(i);
            self.selected.extend(a.min(i)..=a.max(i));
            self.current = Some(i);
        } else {
            self.anchor = Some(i);
            if ctrl && !self.selected.insert(i) {
                self.selected.remove(&i);
                self.current = self.selected.last().copied()
            } else {
                self.selected.insert(i);
                self.current = Some(i)
            }
        }
    }
    pub fn step(&mut self, n: isize, shift: bool) {
        if self.items.is_empty() {
            return;
        }
        let i = self
            .current
            .map(|i| i.saturating_add_signed(n).min(self.items.len() - 1))
            .unwrap_or(0);
        self.select(i, false, shift);
        self.scroll = true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join(format!(
                    "LumenMetadata{}{:?}",
                    std::process::id(),
                    std::thread::current().id()
                ));
            fs::create_dir(&root).unwrap();
            fs::create_dir(root.join("dir")).unwrap();
            for name in ["15.txt", "2.txt", "dir/test.txt", "dir/z.rs"] {
                fs::write(root.join(name), b"ok").unwrap();
            }
            // On Windows, *first enumeration* of a just-populated subfolder
            // can emit a parent LAST_WRITE notification even if timestamps
            // compare equal. Start the cache tests with an already browsed
            // directory. The later write and immediate reads stay unmodified.
            assert_eq!(fs::read_dir(root.join("dir")).unwrap().count(), 2);
            Self(root)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            for name in [
                "15.txt",
                "2.txt",
                "dir/test.txt",
                "dir/z.rs",
                "dir/more.txt",
                "added.txt",
            ] {
                let _ = fs::remove_file(self.0.join(name));
            }
            let _ = fs::remove_dir(self.0.join("dir"));
            let _ = fs::remove_dir(&self.0);
        }
    }
    fn ready(p: &mut Pane, ctx: &egui::Context, hidden: bool) {
        let start = Instant::now();
        for _ in 0..2000 {
            p.poll(ctx, hidden);
            if !p.fresh && !p.loading() {
                assert!(p.error.is_none(), "{:?}", p.error);
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("Directory worker timed out after {:?}", start.elapsed())
    }
    #[test]
    fn explicit_hidden_file_stays_selected_without_exposing_siblings() {
        use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
        let fixture = Fixture::new();
        let ctx = egui::Context::default();
        let path = fixture.0.join("2.txt");
        for file in [&path, &fixture.0.join("15.txt")] {
            unsafe { SetFileAttributesW(&HSTRING::from(file.as_path()), FILE_ATTRIBUTE_HIDDEN) }
                .unwrap();
        }
        let mut p = Pane::new(fixture.0.clone(), false);
        p.items
            .push(Entry::from(path.clone(), path.symlink_metadata().unwrap()));
        p.select(0, false, false);
        p.immediate = true;
        p.wanted.push(path.clone());
        ready(&mut p, &ctx, false);
        assert_eq!(p.entry().unwrap().path, path);
        assert_eq!(p.items.len(), 2);
        p.go(fixture.0.join("dir"));
        ready(&mut p, &ctx, false);
        p.history(true);
        ready(&mut p, &ctx, false);
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.items[0].name, "dir");
    }

    #[test]
    fn filenames() {
        assert!(natural("part2.stl", "part10.stl").is_lt());
        assert!(natural("01", "1").is_gt());
        assert!(natural("b", "a").is_gt());
    }
    #[test]
    fn multiselect_and_search() {
        let fixture = Fixture::new();
        let root = fixture.0.clone();
        let mut p = Pane::new(root.clone(), false);
        let find = |q: &str| {
            scan(
                &Request {
                    path: root.clone(),
                    query: q.to_owned(),
                    hidden: true,
                    direct: None,
                },
                &AtomicBool::new(false),
                |_| {},
                None,
                false,
            )
            .items
        };
        p.items = find("");
        p.resort();
        assert_eq!(p.items.len(), 3);
        assert_eq!(p.items[1].name, "2.txt");
        p.select(0, false, false);
        p.select(2, true, false);
        assert_eq!(p.selected.len(), 2);
        p.select(0, false, true);
        assert_eq!(p.selected.len(), 3);
        p.sort_by(Sort::Size);
        assert_eq!(p.selected.len(), 3);
        assert_eq!(find("ext:txt size:>1").len(), 3);
        assert_eq!(find("kind:code").len(), 1);
        assert_eq!(find("*.txt teST").len(), 1);
        p.go(root.join("dir"));
        p.history(true);
        assert_eq!(p.path, root);
    }
    #[test]
    fn cached_history_tracks_changes_and_selection_by_path() {
        let fixture = Fixture::new();
        let ctx = egui::Context::default();
        let mut p = Pane::new(fixture.0.clone(), false);
        ready(&mut p, &ctx, false);
        let original = p.active.clone().unwrap();
        p.select(2, false, false);
        p.sort_by(Sort::Name);
        assert_eq!(p.entry().unwrap().name, "15.txt");
        p.go(fixture.0.join("dir"));
        ready(&mut p, &ctx, false);
        p.history(true);
        ready(&mut p, &ctx, false);
        assert!(Arc::ptr_eq(&original, p.active.as_ref().unwrap()));
        assert_eq!(p.entry().unwrap().name, "dir");
        p.history(false);
        ready(&mut p, &ctx, false);
        fs::write(fixture.0.join("added.txt"), b"new").unwrap();
        p.history(true);
        ready(&mut p, &ctx, false);
        assert!(!Arc::ptr_eq(&original, p.active.as_ref().unwrap()));
        assert_eq!(p.items.len(), 4);
        assert_eq!(p.entry().unwrap().name, "dir");
        p.reload();
        assert!(p.saved.is_empty());
        assert!(p.active.is_none());
    }
    #[test]
    fn search_index_never_crosses_updates_or_hidden_settings() {
        let fixture = Fixture::new();
        let ctx = egui::Context::default();
        let mut p = Pane::new(fixture.0.clone(), false);
        p.query = "ext:txt".into();
        ready(&mut p, &ctx, false);
        let first = p.index.as_ref().unwrap().entries.clone();
        assert_eq!(p.items.len(), 3);
        p.query = "kind:code".into();
        p.search();
        ready(&mut p, &ctx, false);
        assert_eq!(p.items.len(), 1);
        assert!(Arc::ptr_eq(&first, &p.index.as_ref().unwrap().entries));
        fs::write(fixture.0.join("dir/more.txt"), b"new").unwrap();
        p.query = "ext:txt".into();
        p.search();
        ready(&mut p, &ctx, false);
        assert_eq!(p.items.len(), 4);
        assert!(p.items.iter().any(|e| e.name == "more.txt"));
        // A delayed change notification during the rescan must prevent
        // publishing the stale index. A stable follow-up must be indexable.
        assert!(p
            .index
            .as_ref()
            .is_none_or(|v| !Arc::ptr_eq(&first, &v.entries)));
        p.query = "ext:txt more".into();
        p.search();
        ready(&mut p, &ctx, false);
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.items[0].name, "more.txt");
        assert!(!Arc::ptr_eq(&first, &p.index.as_ref().unwrap().entries));
        let second = p.index.as_ref().unwrap().entries.clone();
        p.query = "*.rs".into();
        p.search();
        ready(&mut p, &ctx, true);
        assert_eq!(p.items.len(), 1);
        assert!(!Arc::ptr_eq(&second, &p.index.as_ref().unwrap().entries));
        p.query = "test".into();
        p.search();
        p.stop();
        p.poll(&ctx, true);
        assert!(!p.loading() && p.active.is_none());
    }
    #[test]
    fn keyboard_prefix_matches_linear_search_in_both_directions() {
        let fixture = Fixture::new();
        let mut p = Pane::new(fixture.0.clone(), false);
        let meta = fixture.0.join("2.txt").metadata().unwrap();
        for name in [
            "alpha", "alpha2", "alpha12", "alpha1", "Alpha22", "gamma", "r2", "r20", "01", "10",
            "βeta", "森", "zebra",
        ] {
            for folder in [true, false] {
                let mut e = Entry::from(fixture.0.join(name), meta.clone());
                e.folder = folder;
                p.items.push(e);
            }
        }
        for desc in [false, true] {
            p.desc = desc;
            p.resort();
            for term in [
                "a", "al", "alpha", "alpha1", "alpha2", "β", "森", "r2", "1", "0", "y", "zeb",
                "unknown",
            ] {
                assert_eq!(
                    p.find_prefix(term),
                    p.items.iter().position(|e| e.lower.starts_with(term)),
                    "{term}"
                );
            }
        }
    }
}
