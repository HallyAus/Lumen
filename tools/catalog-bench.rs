#![allow(dead_code)]
// Run with tools/Measure-Catalog.ps1. The temporary manifest contains a
// verified copy of src/catalog.rs from Git commit d7f7d03.
mod baseline {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/catalog-baseline.rs"));
}
#[path = "../src/preview.rs"]
mod preview;
#[path = "../src/catalog.rs"]
mod revised;
use std::{
    fs,
    hint::black_box,
    io::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

const N: usize = 20;
const LIST_COUNT: usize = 4097 + 8;
const QUERY: &str = "ext:txt bearing p00";
const PREFIX: &str = "zinc";
struct Workload {
    root: PathBuf,
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
}
impl Workload {
    fn new() -> Self {
        let cwd = std::env::current_dir().unwrap().canonicalize().unwrap();
        let evidence = cwd.join("evidence").canonicalize().unwrap();
        assert!(evidence.starts_with(&cwd));
        // Avoid a verbatim path for consistency with the normal launch path.
        let root = std::env::current_dir()
            .unwrap()
            .join("evidence")
            .join(format!("catalog-fixture-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let mut w = Self {
            root,
            files: Vec::new(),
            dirs: Vec::new(),
        };
        for i in 0..8 {
            let folder = w.root.join(format!("Folder {i}"));
            fs::create_dir(&folder).unwrap();
            w.dirs.push(folder);
        }
        for i in 0..8192 {
            let parent = if i < 4096 { &w.root } else { &w.dirs[i % 8] };
            let ext = if i % 5 == 0 { "obj" } else { "txt" };
            let f = parent.join(format!("Bearing p{i:04}.{ext}"));
            let mut file = fs::File::create_new(&f).unwrap();
            w.files.push(f);
            if i % 13 == 0 {
                file.write_all(b"synthetic metadata fixture").unwrap();
            }
        }
        let f = w.root.join("Zinc cap.txt");
        fs::File::create_new(&f).unwrap();
        w.files.push(f);
        w
    }
}
impl Drop for Workload {
    fn drop(&mut self) {
        for f in &self.files {
            fs::remove_file(f).unwrap();
        }
        for d in &self.dirs {
            fs::remove_dir(d).unwrap();
        }
        fs::remove_dir(&self.root).unwrap();
    }
}
#[derive(Default)]
struct Row {
    before: Vec<f64>,
    after: Vec<f64>,
}
impl Row {
    fn report(self, name: &str) {
        let summary = |mut t: Vec<f64>| {
            assert_eq!(t.len(), N);
            t.sort_by(f64::total_cmp);
            ((t[9] + t[10]) / 2.0, t[18])
        };
        let (before, b95) = summary(self.before);
        let (after, a95) = summary(self.after);
        println!(
            "| {name} | {before:.6} | {after:.6} | {b95:.6} | {a95:.6} | {:.2}× |",
            before / after
        )
    }
}
fn duration(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}
macro_rules! ready {
    ($p:expr,$ctx:expr) => {{
        let start = Instant::now();
        loop {
            $p.poll($ctx, false);
            if !$p.fresh && !$p.loading() {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "worker timeout");
            std::thread::yield_now();
        }
        assert!(
            $p.error.is_none() && $p.warning.is_empty(),
            "{:?} {}",
            $p.error,
            $p.warning
        );
    }};
}
macro_rules! query {
    ($p:expr,$ctx:expr,$q:expr) => {{
        $p.query = $q.to_owned();
        $p.search();
        // Neither version gets credit for an intentional typing delay.
        $p.debounce = None;
        $p.fresh = true;
        ready!($p, $ctx);
    }};
}
fn same(a: &baseline::Pane, b: &revised::Pane) {
    assert_eq!(a.current, b.current);
    assert_eq!(a.selected, b.selected);
    assert_eq!(a.items.len(), b.items.len());
    assert!(a.items.iter().zip(&b.items).all(|(x, y)| x.path == y.path
        && x.name == y.name
        && x.ext == y.ext
        && x.lower == y.lower
        && x.folder == y.folder
        && x.len == y.len
        && x.attrs == y.attrs
        && x.modified == y.modified));
}
// Swap test order on every pair. Validate output after stopping the timer.
macro_rules! measure {
    ($row:expr,$i:expr,$a:block,$b:block) => {{
        let mut a=|| { let t=Instant::now(); $a duration(t) };
        let mut b=|| { let t=Instant::now(); $b duration(t) };
        let (x,y)=if $i%2==0 {(a(),b())}else{let y=b();(a(),y)};
        $row.before.push(x); $row.after.push(y);
    }}
}
fn main() {
    let work = Workload::new();
    let root = &work.root;
    let sub = &work.dirs[0];
    let ctx = &egui::Context::default();
    println!(
        "| Task | Old median ms | New median ms | Old p95 ms | New p95 ms | Median speed ratio |"
    );
    println!("|---|---:|---:|---:|---:|---:|");
    let mut list = Row::default();
    let mut recursive = Row::default();
    let mut a = baseline::Pane::new(root.clone(), false);
    let mut b = revised::Pane::new(root.clone(), false);
    ready!(a, ctx);
    ready!(b, ctx);
    same(&a, &b);
    assert_eq!(a.items.len(), LIST_COUNT);
    for i in 0..N {
        let mut a = baseline::Pane::new(root.clone(), false);
        let mut b = revised::Pane::new(root.clone(), false);
        measure!(
            list,
            i,
            {
                ready!(a, ctx);
            },
            {
                ready!(b, ctx);
            }
        );
        same(&a, &b);
        measure!(
            recursive,
            i,
            {
                query!(a, ctx, QUERY);
            },
            {
                query!(b, ctx, QUERY);
            }
        );
        same(&a, &b);
        assert_eq!(a.items.len(), 80);
    }
    list.report("Read and sort a fresh folder");
    recursive.report("First search including metadata collection");
    let mut sort = Row::default();
    let mut prefix = Row::default();
    for i in 0..N {
        measure!(
            sort,
            i,
            {
                a.sort_by(baseline::Sort::Name);
            },
            {
                b.sort_by(revised::Sort::Name);
            }
        );
        same(&a, &b);
        if a.desc {
            a.sort_by(baseline::Sort::Name);
            b.sort_by(revised::Sort::Name);
        }
        let old = || {
            let q = black_box(PREFIX);
            a.items.iter().position(|e| e.lower.starts_with(q))
        };
        let new = || b.find_prefix(black_box(PREFIX));
        assert_eq!(old(), new());
        assert!(old().is_some());
        let t = Instant::now();
        for _ in 0..64 {
            black_box(old());
        }
        prefix.before.push(duration(t) / 64.);
        let t = Instant::now();
        for _ in 0..64 {
            black_box(new());
        }
        prefix.after.push(duration(t) / 64.);
    }
    sort.report("Reverse name order");
    prefix.report("Type to jump to Zinc cap");
    let mut nav = Row::default();
    a.reload();
    b.reload();
    ready!(a, ctx);
    ready!(b, ctx);
    same(&a, &b);
    a.go(sub.clone());
    b.go(sub.clone());
    ready!(a, ctx);
    ready!(b, ctx);
    same(&a, &b);
    for i in 0..N {
        measure!(
            nav,
            i,
            {
                a.history(true);
                ready!(a, ctx);
            },
            {
                b.history(true);
                ready!(b, ctx);
            }
        );
        same(&a, &b);
        assert_eq!(a.items.len(), LIST_COUNT);
        a.history(false);
        b.history(false);
        ready!(a, ctx);
        ready!(b, ctx);
        same(&a, &b);
    }
    nav.report("Back to the recently viewed parent folder");
    a.history(true);
    b.history(true);
    ready!(a, ctx);
    ready!(b, ctx);
    query!(a, ctx, QUERY);
    query!(b, ctx, QUERY);
    same(&a, &b);
    let mut exact = Row::default();
    for i in 0..N {
        a.clear_query();
        b.clear_query();
        ready!(a, ctx);
        ready!(b, ctx);
        same(&a, &b);
        measure!(
            exact,
            i,
            {
                query!(a, ctx, QUERY);
            },
            {
                query!(b, ctx, QUERY);
            }
        );
        same(&a, &b);
        assert_eq!(a.items.len(), 80);
    }
    exact.report("Repeat the same recursive search");
    let mut different = Row::default();
    for i in 0..N {
        let q = format!("ext:txt bearing p{:02}", i + 40);
        measure!(
            different,
            i,
            {
                query!(a, ctx, q);
            },
            {
                query!(b, ctx, q);
            }
        );
        same(&a, &b);
        assert_eq!(a.items.len(), 80);
    }
    different.report("New query in a recently searched tree");
    // A write must invalidate the prior folder snapshot and recursive index.
    let new = root.join("Changed.txt");
    fs::File::create_new(&new).unwrap();
    b.clear_query();
    ready!(b, ctx);
    assert!(b.items.iter().any(|entry| entry.path == new));
    query!(b, ctx, "changed");
    assert_eq!(b.items.len(), 1);
    fs::remove_file(new).unwrap();
    b.clear_query();
    ready!(b, ctx);
    assert_eq!(b.items.len(), LIST_COUNT);
    println!("\nAll result comparisons and change checks passed.");
}
