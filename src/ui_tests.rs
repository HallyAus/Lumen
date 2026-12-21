use super::*;
use eframe::App as _;
use egui::{vec2, Event, Modifiers, Pos2, RawInput, Rect};
struct UiTest {
    ctx: Context,
    app: App,
    folder: PathBuf,
}
impl UiTest {
    fn new() -> Self {
        Self::with_settings(Settings::default())
    }
    fn with_settings(prefs: Settings) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "LumenUiTest{}{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&folder).unwrap();
        fs::create_dir(folder.join("Alpha")).unwrap();
        fs::write(folder.join("B.txt"), "Bravo").unwrap();
        fs::write(folder.join("Alpha/Deep.txt"), "Delta").unwrap();
        let ctx = Context::default();
        let app = App::new(
            &eframe::CreationContext::_new_kittest(ctx.clone()),
            prefs,
            folder.join("B.txt"),
            false,
            false,
            None,
        );
        let mut test = Self { ctx, app, folder };
        test.frame(vec![], Modifiers::NONE);
        test.ready();
        test
    }
    fn frame(&mut self, events: Vec<Event>, m: Modifiers) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 800.))),
            events,
            modifiers: m,
            focused: true,
            ..Default::default()
        };
        let _ = self.ctx.run(raw, |ctx| {
            self.app.update(ctx, &mut eframe::Frame::_new_kittest())
        });
    }
    fn ready(&mut self) {
        for _ in 0..300 {
            self.frame(vec![], Modifiers::NONE);
            if self.app.tabs.iter().all(|p| !p.loading() && !p.fresh) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("Folder listing did not complete")
    }
    fn press(&mut self, k: Key, m: Modifiers) {
        for pressed in [true, false] {
            self.frame(
                vec![Event::Key {
                    key: k,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: m,
                }],
                m,
            );
        }
    }
    fn key(&mut self, k: Key) {
        self.press(k, Modifiers::NONE)
    }
}
impl Drop for UiTest {
    fn drop(&mut self) {
        self.app.tabs.clear();
        for file in ["Alpha/Deep.txt", "B.txt"] {
            let _ = fs::remove_file(self.folder.join(file));
        }
        let _ = fs::remove_dir(self.folder.join("Alpha"));
        let _ = fs::remove_dir(&self.folder);
    }
}
#[test]
fn quick_preview_tabs_split_and_history() {
    let mut t = UiTest::new();
    assert_eq!(t.app.p().items.len(), 2);
    assert_eq!(t.app.p().current, Some(1));
    t.key(Key::Space);
    assert!(t.app.quick);
    t.key(Key::ArrowLeft);
    assert_eq!(t.app.p().current, Some(0));
    t.key(Key::Escape);
    assert!(!t.app.quick);
    t.key(Key::Enter);
    t.ready();
    assert_eq!(t.app.p().path, t.folder.join("Alpha"));
    t.press(Key::ArrowLeft, Modifiers::ALT);
    t.ready();
    assert_eq!(t.app.p().path, t.folder);
    t.press(Key::T, Modifiers::CTRL);
    t.ready();
    assert_eq!(t.app.tabs.len(), 2);
    t.press(Key::Tab, Modifiers::CTRL);
    assert_eq!(t.app.active, 0);
    t.key(Key::F9);
    assert_eq!(t.app.right, Some(1));
    t.key(Key::Tab);
    assert_eq!(t.app.active, 1);
    t.press(Key::W, Modifiers::CTRL);
    assert_eq!((t.app.tabs.len(), t.app.right, t.app.active), (1, None, 0));
}
#[test]
fn recursive_search_text_focus_and_recycle_confirmation() {
    let mut t = UiTest::new();
    t.press(Key::F, Modifiers::CTRL);
    t.frame(vec![Event::Text("deep ext:txt".into())], Modifiers::NONE);
    assert_eq!(t.app.p().query, "deep ext:txt");
    t.key(Key::Enter);
    t.ready();
    assert_eq!(t.app.p().items.len(), 1);
    assert_eq!(t.app.p().items[0].name, "Deep.txt");
    t.key(Key::ArrowDown);
    t.key(Key::Delete);
    assert!(matches!(t.app.dialog, Some(Dialog::Recycle(_))));
    t.key(Key::Escape);
    assert!(t.app.dialog.is_none());
    assert!(t.folder.join("Alpha/Deep.txt").exists());
    t.key(Key::Escape);
    t.ready();
    assert_eq!(t.app.p().items.len(), 2);
}
#[test]
fn mouse_select_then_space_and_rename_cancel() {
    let mut t = UiTest::new();
    let pos = egui::pos2(348., 138.);
    for pressed in [true, false] {
        t.frame(
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
            Modifiers::NONE,
        );
    }
    assert_eq!(t.app.p().entry().unwrap().name, "Alpha");
    t.key(Key::Space);
    assert!(t.app.quick);
    t.key(Key::Space);
    assert!(!t.app.quick);
    t.key(Key::F2);
    assert!(matches!(t.app.dialog, Some(Dialog::Input { .. })));
    t.key(Key::Escape);
    assert!(t.app.dialog.is_none());
    assert!(t.folder.join("Alpha").is_dir());
}

#[test]
fn on_demand_defers_decoding_until_space_and_keeps_cached_preview() {
    let mut t = UiTest::with_settings(Settings {
        manual_preview: true,
        thumbnails: true,
        grid: true,
        ..Default::default()
    });
    let key = depot::Key::new(t.app.p().entry().unwrap(), 0, false, false);
    for _ in 0..8 {
        t.frame(vec![], Modifiers::NONE);
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(t.app.depot.cached(&key).is_none());
    t.key(Key::Space);
    for _ in 0..100 {
        t.frame(vec![], Modifiers::NONE);
        if t.app.depot.cached(&key).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(matches!(t.app.depot.cached(&key),Some(depot::Content::Text(s)) if s=="Bravo"));
    t.key(Key::Escape);
    t.key(Key::ArrowUp);
    assert!(t
        .app
        .depot
        .cached(&depot::Key::new(
            t.app.p().entry().unwrap(),
            0,
            false,
            false
        ))
        .is_none());
    assert!(t.app.depot.cached(&key).is_some());
}
