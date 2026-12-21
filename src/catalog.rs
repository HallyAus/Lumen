use notify::Watcher;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::{BTreeSet, HashSet},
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
        let folder = meta.is_dir();
        Self {
            lower: name.to_lowercase(),
            ext: if folder {
                String::new()
            } else {
                path.extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
            },
            path,
            name,
            folder,
            len: meta.len(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            attrs: meta.file_attributes(),
        }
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
fn matches(e: &Entry, terms: &[&str]) -> bool {
    terms.iter().all(|&q| {
        if let Some(x) = q.strip_prefix("ext:").or_else(|| q.strip_prefix("*.")) {
            return !e.folder && e.ext == x.trim_start_matches('.');
        }
        if let Some(x) = q.strip_prefix("kind:") {
            return e.kind().eq_ignore_ascii_case(x);
        }
        if let Some(x) = q.strip_prefix("size:") {
            if let Some(rest) = x.strip_prefix(['>', '<']) {
                let n = rest.trim_end_matches(|c: char| c.is_alphabetic());
                let unit = match &rest[n.len()..] {
                    "kb" | "k" => 1024,
                    "mb" | "m" => 1024 * 1024,
                    "gb" | "g" => 1024 * 1024 * 1024,
                    "b" | "" => 1,
                    _ => return false,
                };
                if let Ok(n) = n.parse::<u64>() {
                    let n = n.saturating_mul(unit);
                    return !e.folder
                        && if x.starts_with('>') {
                            e.len > n
                        } else {
                            e.len < n
                        };
                }
            }
        }
        e.lower.contains(q.trim_matches('*'))
    })
}
const MAX_HITS: usize = 50000;
#[derive(Default)]
struct Results {
    items: Vec<Entry>,
    error: Option<String>,
    skipped: usize,
    limited: bool,
}
fn scan(
    path: &Path,
    query: &str,
    hidden: bool,
    cancel: &AtomicBool,
    mut send: impl FnMut(Vec<Entry>),
) -> Results {
    let q = query.trim().to_lowercase();
    let terms = q.split_whitespace().collect::<Vec<_>>();
    let recursive = !q.is_empty();
    let mut stack = vec![path.to_owned()];
    let mut out = Results::default();
    let mut update = Instant::now();
    let mut hits = 0;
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
            let Ok((file, m)) = x.and_then(|x| x.metadata().map(|m| (x, m))) else {
                out.skipped += 1;
                continue;
            };
            let attrs = m.file_attributes();
            if !hidden && attrs & 6 != 0 {
                continue;
            }
            if recursive && m.is_dir() && attrs & (0x400 | 0x1000 | 0x40000 | 0x400000) == 0 {
                stack.push(file.path())
            }
            let e = Entry::from(file.path(), m);
            if !recursive || matches(&e, &terms) {
                out.items.push(e);
                hits += 1;
                if recursive && hits >= MAX_HITS {
                    out.limited = true;
                    return out;
                }
                if update.elapsed() > Duration::from_millis(120) && out.items.len() >= 32 {
                    send(std::mem::take(&mut out.items));
                    update = Instant::now();
                }
            }
        }
    }
    out
}
struct Task {
    rx: mpsc::Receiver<Result<Vec<Entry>, Results>>,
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
    watch: Option<notify::RecommendedWatcher>,
    changed: Arc<AtomicBool>,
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
            watch: None,
            changed: Arc::new(AtomicBool::new(false)),
            refresh: None,
        }
    }
    pub fn loading(&self) -> bool {
        self.task.is_some() || self.debounce.is_some()
    }
    pub fn entry(&self) -> Option<&Entry> {
        self.current.and_then(|i| self.items.get(i))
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
        self.watch = None;
        self.refresh = None;
        self.changed = Arc::new(AtomicBool::new(false));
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
    pub fn clear_query(&mut self) {
        self.immediate = false;
        self.query.clear();
        self.debounce = None;
        self.task = None;
        self.items.clear();
        self.clear_selection();
        self.reset_scroll = true;
        self.fresh = true;
    }
    pub fn search(&mut self) {
        self.immediate = false;
        self.wanted.clear();
        self.previous = None;
        self.clear_selection();
        self.task = None;
        self.items.clear();
        self.reset_scroll = true;
        self.fresh = false;
        self.debounce = Some(Instant::now() + Duration::from_millis(220))
    }
    pub fn reload(&mut self) {
        self.immediate = false;
        if !self.items.is_empty() {
            self.wanted = self.paths();
            self.previous = self.entry().map(|e| e.path.clone());
        }
        self.task = None;
        self.fresh = true;
        self.debounce = None;
    }
    pub fn stop(&mut self) {
        self.task = None;
        self.debounce = None;
        self.warning = "Search stopped".into();
    }
    fn start(&mut self, ctx: &egui::Context, hidden: bool) {
        self.fresh = false;
        self.debounce = None;
        self.error = None;
        self.warning.clear();
        let first = if std::mem::take(&mut self.immediate) {
            self.entry().map(|e| e.path.clone())
        } else {
            self.clear_selection();
            self.items.clear();
            None
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.task = Some(Task {
            rx,
            cancel: cancel.clone(),
        });
        let path = self.path.clone();
        let query = self.query.clone();
        let context = ctx.clone();
        std::thread::spawn(move || {
            let dedup = |batch: &mut Vec<Entry>| {
                if let Some(p) = &first {
                    batch.retain(|item| !item.path.as_os_str().eq_ignore_ascii_case(p.as_os_str()))
                }
            };
            let mut result = scan(&path, &query, hidden, &cancel, |mut batch| {
                dedup(&mut batch);
                let _ = tx.send(Ok(batch));
                context.request_repaint();
            });
            dedup(&mut result.items);
            let _ = tx.send(Err(result));
            context.request_repaint();
        });
        if self.watch.is_none() && crate::preview::is_local(&self.path) {
            let changed = self.changed.clone();
            let ctx = ctx.clone();
            if let Ok(mut watcher) =
                notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
                    if e.is_ok_and(|v| !v.kind.is_access()) {
                        changed.store(true, Mem::Relaxed);
                        ctx.request_repaint();
                    }
                })
            {
                if watcher
                    .watch(&self.path, notify::RecursiveMode::NonRecursive)
                    .is_ok()
                {
                    self.watch = Some(watcher)
                }
            }
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context, hidden: bool) {
        if self.changed.swap(false, Mem::Relaxed) && self.query.is_empty() {
            self.refresh = Some(Instant::now() + Duration::from_millis(350));
        }
        if let Some(t) = self.refresh {
            if !self.loading() && Instant::now() >= t {
                self.refresh = None;
                self.reload()
            } else {
                ctx.request_repaint_after(Duration::from_millis(360))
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
                Ok(Ok(mut part)) => self.items.append(&mut part),
                Ok(Err(mut end)) => {
                    self.task = None;
                    self.error = end.error;
                    if end.limited {
                        self.warning = "First 50,000 matches".into()
                    }
                    if end.skipped > 0 {
                        self.warning
                            .push_str(&format!("  {} inaccessible", end.skipped))
                    }
                    self.items.append(&mut end.items);
                    if !self.selected.is_empty() {
                        self.wanted = self.paths();
                        self.previous = self.entry().map(|e| e.path.clone())
                    }
                    self.resort();
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.task = None;
                    self.error = Some("Folder task interrupted".into())
                }
            }
        }
    }
    fn resort(&mut self) {
        order(&mut self.items, self.sort, self.desc);
        self.clear_selection();
        if !self.wanted.is_empty() {
            let wanted = std::mem::take(&mut self.wanted)
                .into_iter()
                .collect::<HashSet<_>>();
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
    #[test]
    fn filenames() {
        assert!(natural("part2.stl", "part10.stl").is_lt());
        assert!(natural("01", "1").is_gt());
        assert!(natural("b", "a").is_gt());
    }
    #[test]
    fn multiselect_and_search() {
        let root = std::env::temp_dir().join(format!("LumenFixtures{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("dir")).unwrap();
        for s in ["15.txt", "2.txt", "dir/test.txt", "dir/z.rs"] {
            fs::write(root.join(s), b"ok").unwrap();
        }
        let mut p = Pane::new(root.clone(), false);
        let find = |q| scan(&root, q, true, &AtomicBool::new(false), |_| {}).items;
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
        fs::remove_dir_all(root).unwrap();
    }
}
