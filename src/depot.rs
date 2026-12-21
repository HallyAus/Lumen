use crate::{
    catalog::Entry,
    mesh,
    preview::{self, Preview},
};
use egui::*;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{mpsc, Arc, Condvar, Mutex},
    time::SystemTime,
};
const MAX_BYTES: usize = 144 * 1024 * 1024;
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Key {
    path: PathBuf,
    modified: SystemTime,
    len: u64,
    page: usize,
    small: bool,
    folder: bool,
    hidden: bool,
    offline: bool,
}
impl Key {
    pub fn new(e: &Entry, page: usize, small: bool, hidden: bool) -> Self {
        Self {
            path: e.path.clone(),
            modified: e.modified,
            len: e.len,
            page,
            small,
            folder: e.folder,
            hidden,
            offline: e.offline(),
        }
    }
}
pub enum Content {
    Picture(TextureHandle, usize),
    Text(String),
    Model(mesh::Mesh),
    Folder(Vec<Entry>, bool),
    Unavailable(String),
}
enum Raw {
    Decoded(Preview),
    Model(mesh::Mesh),
    Folder(Vec<Entry>, bool),
}
struct Record {
    content: Content,
    bytes: usize,
    stamp: u64,
}
type Job = Result<Raw, String>;
fn fetch(k: &Key) -> Job {
    if !preview::is_local(&k.path) {
        return Err("Automatic previews are disabled for network and device paths.".into());
    }
    if k.offline {
        return Err("Make this cloud file available offline to preview it.".into());
    }
    if k.folder {
        use std::os::windows::fs::MetadataExt;
        let mut list = Vec::new();
        let mut more = false;
        let meta = std::fs::symlink_metadata(&k.path).map_err(|e| e.to_string())?;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("Open the linked folder to browse it.".into());
        }
        for item in std::fs::read_dir(&k.path)
            .map_err(|e| e.to_string())?
            .flatten()
        {
            let Ok(m) = item.metadata() else { continue };
            if !k.hidden && m.file_attributes() & 6 != 0 {
                continue;
            }
            if list.len() >= 100 {
                more = true;
                break;
            }
            list.push(Entry::from(item.path(), m));
        }
        list.sort_by(|a, b| b.folder.cmp(&a.folder).then(a.lower.cmp(&b.lower)));
        return Ok(Raw::Folder(list, more));
    }
    if k.small {
        return Ok(Raw::Decoded(
            preview::thumbnail(&k.path, 220)
                .or_else(|| {
                    let ext = k.path.extension()?.to_string_lossy().to_ascii_lowercase();
                    if matches!(ext.as_str(), "stl" | "3mf" | "obj") && k.len <= 16 * 1024 * 1024 {
                        mesh::thumbnail(&k.path, 220)
                            .ok()
                            .map(|rgba| Preview::Raster {
                                width: 220,
                                height: 220,
                                rgba,
                                pages: 1,
                            })
                    } else {
                        None
                    }
                })
                .unwrap_or(Preview::Unsupported),
        ));
    }
    let ext = k
        .path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if matches!(ext.as_str(), "3mf" | "obj" | "stl") {
        return mesh::load(&k.path).map(Raw::Model);
    }
    preview::load(&k.path, k.page, 1920).map(Raw::Decoded)
}
#[derive(Default)]
struct Queue {
    jobs: VecDeque<Key>,
    busy: HashSet<Key>,
    shutdown: bool,
}
type Shared = Arc<(Mutex<Queue>, Condvar)>;
pub struct Depot {
    queues: [Shared; 2],
    rx: mpsc::Receiver<(Key, Job)>,
    cache: HashMap<Key, Record>,
    bytes: usize,
    stamp: u64,
}
impl Drop for Depot {
    fn drop(&mut self) {
        for q in &self.queues {
            q.0.lock().unwrap().shutdown = true;
            q.1.notify_all();
        }
    }
}
impl Depot {
    pub fn new(ctx: &Context) -> Self {
        let queues: [Shared; 2] = Default::default();
        let (tx, rx) = mpsc::sync_channel(5);
        for i in 0..4 {
            let shared = queues[i / 2].clone();
            let tx = tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || loop {
                let task = {
                    let (lock, wait) = &*shared;
                    let mut q = lock.lock().unwrap();
                    while q.jobs.is_empty() && !q.shutdown {
                        q = wait.wait(q).unwrap()
                    }
                    if q.shutdown {
                        return;
                    }
                    let task = q.jobs.pop_front().unwrap();
                    q.busy.insert(task.clone());
                    task
                };
                let result = std::panic::catch_unwind(|| fetch(&task))
                    .unwrap_or(Err("This file could not be decoded.".into()));
                if tx.send((task, result)).is_err() {
                    return;
                }
                ctx.request_repaint();
            });
        }
        Self {
            queues,
            rx,
            cache: HashMap::new(),
            bytes: 0,
            stamp: 0,
        }
    }
    pub fn poll(&mut self, ctx: &Context) {
        for _ in 0..5 {
            let Ok((k, res)) = self.rx.try_recv() else {
                break;
            };
            self.queues[k.small as usize]
                .0
                .lock()
                .unwrap()
                .busy
                .remove(&k);
            let (content, bytes) = match res {
                Ok(Raw::Model(m)) => {
                    let len = m.bytes();
                    (Content::Model(m), len)
                }
                Ok(Raw::Folder(v, b)) => {
                    let size = v.len() * 640;
                    (Content::Folder(v, b), size)
                }
                Ok(Raw::Decoded(Preview::Raster {
                    width,
                    height,
                    rgba,
                    pages,
                })) if width > 0 && height > 0 && width * height * 4 == rgba.len() => {
                    let image = ColorImage::from_rgba_unmultiplied([width, height], &rgba);
                    (
                        Content::Picture(
                            ctx.load_texture("preview", image, TextureOptions::LINEAR),
                            pages,
                        ),
                        rgba.len(),
                    )
                }
                Ok(Raw::Decoded(Preview::Text(s))) => {
                    let size = s.len();
                    (Content::Text(s), size)
                }
                Err(msg) => (Content::Unavailable(msg), 0),
                _ => (
                    Content::Unavailable("No preview available for this file type.".into()),
                    0,
                ),
            };
            if let Some(old) = self.cache.remove(&k) {
                self.bytes -= old.bytes
            }
            while !self.cache.is_empty()
                && (self.bytes + bytes > MAX_BYTES || self.cache.len() >= 340)
            {
                let key = self
                    .cache
                    .iter()
                    .min_by_key(|(_, v)| v.stamp)
                    .unwrap()
                    .0
                    .clone();
                self.bytes -= self.cache.remove(&key).unwrap().bytes;
            }
            self.stamp += 1;
            self.bytes += bytes;
            self.cache.insert(
                k,
                Record {
                    content,
                    bytes,
                    stamp: self.stamp,
                },
            );
            ctx.request_repaint();
        }
    }
    pub fn cached(&self, k: &Key) -> Option<&Content> {
        self.cache.get(k).map(|r| &r.content)
    }
    pub fn cancel_pending(&self) {
        for q in &self.queues {
            q.0.lock().unwrap().jobs.clear()
        }
    }
    pub fn clear(&mut self) {
        self.cache.clear();
        self.bytes = 0
    }
    pub fn get(&mut self, key: &Key) -> Option<&Content> {
        self.stamp += 1;
        if let Some(record) = self.cache.get_mut(key) {
            record.stamp = self.stamp;
            return Some(&record.content);
        }
        let shared = &self.queues[key.small as usize];
        let mut q = shared.0.lock().unwrap();
        if !q.busy.contains(key) && !q.jobs.contains(key) {
            if key.small {
                if q.jobs.len() >= 72 {
                    q.jobs.pop_front();
                }
                q.jobs.push_back(key.clone());
            } else {
                q.jobs.clear();
                q.jobs.push_front(key.clone());
            }
            shared.1.notify_one()
        }
        None
    }
}
