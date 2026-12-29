use gpui_kit::{
    AnyWindowHandle, App, AppContext, SharedString, TestAppContext, Window, test::TestWindowExt,
};
use launchy_core::{Action, Change, Direction, Failure, OnError, Origin, Processes, Profile};
use launchy_store::{Config, Store};
use launchy_ui::{
    backend::{Devices, Platform},
    init_studio, open_studio_with, studio_window_options,
};
use std::{
    fs::File,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[path = "../../launchy-core/tests/support/mod.rs"]
mod fixture;
mod support;

#[derive(Clone, Default)]
struct Mock {
    os: fixture::System,
    gate: Option<Arc<Mutex<mpsc::Receiver<()>>>>,
}
impl Platform for Mock {
    fn devices(&self) -> Option<Devices> {
        Some(Devices {
            audio: Box::new(self.os.clone()),
            clock: Box::new(self.os.clone()),
            apps: Box::new(self.clone()),
        })
    }
}
impl Processes for Mock {
    fn running(&mut self) -> Result<Vec<String>, Failure> {
        self.os.running()
    }
    fn start(&mut self, path: &str, again: bool) -> Result<Change, Failure> {
        self.os.start(path, again)
    }
    fn window_ready(&mut self) -> Result<bool, Failure> {
        if let Some(gate) = &self.gate {
            gate.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(8))
                .unwrap();
        }
        self.os.window_ready()
    }
    fn close(&mut self, path: &str, timeout: Duration) -> Result<Change, Failure> {
        self.os.close(path, timeout)
    }
}

struct Ui<'a> {
    cx: &'a mut TestAppContext,
    handle: AnyWindowHandle,
    store: Store,
    root: tempfile::TempDir,
}
impl<'a> Ui<'a> {
    fn open(cx: &'a mut TestAppContext, profiles: Vec<Profile>, platform: Mock) -> Self {
        // Real profile workers wake the foreground executor from another thread.
        cx.executor().allow_parking();
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path());
        store
            .save(&Config {
                profiles,
                ..Default::default()
            })
            .unwrap();
        let opening = cx.update(|cx| {
            init_studio(cx);
            open_studio_with(
                studio_window_options(cx),
                store.clone(),
                Arc::new(platform),
                cx,
            )
        });
        cx.run_until_parked();
        let handle = support::ready(opening).unwrap();
        Self {
            cx,
            handle,
            root,
            store,
        }
    }
    fn frame<T>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> T) -> T {
        let value = self
            .cx
            .update_window(self.handle, |_, w, cx| {
                w.render_frame(cx);
                f(w, cx)
            })
            .unwrap();
        self.cx.run_until_parked();
        value
    }
    fn click(&mut self, id: impl Into<SharedString>) {
        self.frame(|w, cx| w.click(id.into(), cx));
    }
    fn press(&mut self, key: &str) {
        self.frame(|w, cx| w.press(key, cx));
    }
    fn enter(&mut self, value: &str) {
        self.press("ctrl-a");
        self.frame(|w, cx| w.input(value, cx));
    }
    fn wait(&mut self, id: &'static str, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let label =
                self.frame(|w, _| w.try_find(id).and_then(|e| e.label().map(str::to_string)));
            if label.as_deref().is_some_and(|s| s.contains(text)) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "expected {id}: {text}, found {label:?}"
            );
            std::thread::yield_now();
        }
    }
    fn profile(&self) -> Profile {
        self.store.load().unwrap().profiles.remove(0)
    }
}

#[gpui_kit::test]
fn u1_u2_focus_crud_and_leave(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, vec![], Mock::default());
    ui.press("tab");
    ui.press("tab");
    ui.press("shift-tab");
    ui.press("space");
    ui.press("escape");
    assert_eq!(ui.frame(|w, _| w.find("new-profile").focused()), Some(true));
    ui.press("enter");
    ui.enter("Draft");
    ui.press("ctrl-w");
    ui.click("cancel");
    ui.frame(|w, cx| w.input("!", cx));
    ui.click("confirm");
    assert_eq!(ui.profile().name, "Draft!");
    ui.click("rename");
    ui.enter("Focus");
    ui.press("ctrl-s");
    assert_eq!(ui.profile().name, "Focus");
    ui.click("copy");
    ui.click("confirm");
    let profiles = ui.store.load().unwrap().profiles;
    assert_eq!(profiles[1].name, "Focus copy");
    assert_ne!(profiles[0].id, profiles[1].id);
    ui.click("policy");
    assert_eq!(ui.frame(|w, _| w.find("launch").disabled()), Some(true));
    ui.click(format!("profile-{}", profiles[0].id));
    ui.click("cancel");
    ui.press("ctrl-w");
    ui.click("discard");
    assert!(ui.cx.update_window(ui.handle, |_, _, _| ()).is_err());
    assert_eq!(
        ui.store.load().unwrap().profiles[1].on_error,
        OnError::Continue
    );
}

#[gpui_kit::test]
fn u2_links_move_restore_and_delete(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, vec![fixture::live()], Mock::default());
    let p = ui.profile();
    let source = p.launch[2].id;
    let close = p.shutdown[0].id;
    ui.click("tab-shutdown");
    ui.click(format!("menu-{close}"));
    ui.press("tab");
    if ui.frame(|w, _| w.find(SharedString::from(format!("up-{close}"))).focused()) == Some(true) {
        ui.press("tab");
    }
    ui.press("enter");
    ui.press("ctrl-s");
    assert_eq!(ui.profile().shutdown[1].id, close);
    assert_eq!(ui.profile().shutdown[1].origin, Origin::Auto(source));
    ui.click(format!("edit-{close}"));
    ui.click("editor-delay");
    ui.click("confirm");
    assert_eq!(ui.profile().shutdown[1].origin, Origin::Edited(source));
    ui.click("tab-launch");
    ui.click(format!("menu-{source}"));
    ui.click(format!("restore-{source}"));
    ui.click("confirm");
    assert_eq!(ui.profile().shutdown[1].origin, Origin::Auto(source));
    ui.click("tab-shutdown");
    ui.click(format!("menu-{close}"));
    ui.click(format!("remove-{close}"));
    ui.click("save");
    assert!(ui.profile().suppressed.contains(&source));
    ui.click("tab-launch");
    ui.click(format!("menu-{source}"));
    ui.click(format!("restore-{source}"));
    ui.click("save");
    assert_eq!(
        ui.profile().shutdown.last().unwrap().origin,
        Origin::Auto(source)
    );
    ui.click("tab-shutdown");
    ui.click("add-step");
    ui.click("editor-delay");
    ui.click("confirm");
    assert_eq!(ui.profile().shutdown.last().unwrap().origin, Origin::Manual);
    ui.click("delete");
    ui.click("cancel");
    assert_eq!(ui.profile().id, p.id);
    ui.click("delete");
    ui.click("confirm");
    assert!(ui.store.load().unwrap().profiles.is_empty());
}

#[gpui_kit::test]
fn u2_conflict_keeps_draft_until_reload_is_confirmed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, vec![fixture::live()], Mock::default());
    ui.click("rename");
    ui.enter("My draft");
    let mut updated = ui.store.load().unwrap();
    updated.profiles[0].rename("Other writer").unwrap();
    ui.store.save(&updated).unwrap();
    ui.click("confirm");
    ui.wait("error", "configuration changed");
    assert_eq!(ui.profile().name, "Other writer");
    ui.click("rename");
    ui.frame(|w, cx| w.press("end", cx));
    ui.frame(|w, cx| w.input("!", cx));
    ui.click("confirm");
    ui.wait("error", "configuration changed");
    assert!(ui.frame(|w, _| {
        w.find(SharedString::from(format!(
            "profile-{}",
            updated.profiles[0].id
        )))
        .label()
            == Some("My draft!")
    }));
    ui.click("retry");
    ui.click("cancel");
    assert!(ui.frame(|w, _| {
        w.try_find("retry").is_some()
            && w.find("error")
                .label()
                .unwrap()
                .contains("configuration changed")
    }));
    ui.click("retry");
    ui.click("discard");
    assert!(ui.frame(|w, _| {
        w.find(SharedString::from(format!(
            "profile-{}",
            updated.profiles[0].id
        )))
        .label()
            == Some("Other writer")
    }));
}

#[gpui_kit::test]
fn u2_discarded_copy_source_does_not_fall_back_to_another_profile(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, vec![fixture::live()], Mock::default());
    ui.click("new-profile");
    ui.enter("Second");
    ui.store.save(&ui.store.load().unwrap()).unwrap();
    ui.click("confirm");
    ui.wait("error", "configuration changed");
    ui.click("copy");
    ui.click("discard");
    assert!(ui.frame(|w, _| w.try_find("confirm").is_none() && w.find("launch").visible()));
}

#[gpui_kit::test]
fn u4_busy_preserves_skip_and_close_waits_for_worker(cx: &mut TestAppContext) {
    let (send, recv) = mpsc::channel();
    let fake = Mock {
        gate: Some(Arc::new(Mutex::new(recv))),
        ..Default::default()
    };
    let mut ui = Ui::open(cx, vec![fixture::live()], fake.clone());
    let first = ui.profile().launch[0].id;
    ui.click(format!("skip-{first}"));
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(ui.root.path().join("run.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    ui.click("launch");
    ui.wait("error", "Another run");
    drop(lock);
    let resize = |ui: &mut Ui, width| {
        ui.cx.simulate_window_resize(
            ui.handle,
            gpui_kit::size(gpui_kit::px(width), gpui_kit::px(650.)),
        )
    };
    resize(&mut ui, 800.);
    ui.click("profiles");
    resize(&mut ui, 1120.);
    ui.frame(|w, cx| {
        w.click("launch", cx);
        w.click("launch", cx);
    });
    ui.wait("run-status", "Waiting for OBS Studio");
    resize(&mut ui, 800.);
    assert!(ui.frame(|w, _| w.try_find("run-status").is_some()));
    assert_eq!(ui.frame(|w, _| w.find("shutdown").disabled()), Some(true));
    ui.press("ctrl-w");
    ui.wait("error", "Please wait");
    send.send(()).unwrap();
    ui.wait("run-status", "Launch completed");
    assert_eq!(
        fake.os.drain(),
        [
            "Recording usb",
            r"open C:\Apps\OBS Studio.exe false",
            "window",
            "wait 2000",
            r"open C:\Apps\Chat.exe false"
        ]
    );
    ui.press("ctrl-w");
    assert!(ui.cx.update_window(ui.handle, |_, _, _| ()).is_err());
}

#[gpui_kit::test]
fn u4_stop_and_continue_show_distinct_step_outcomes(cx: &mut TestAppContext) {
    let mut fake = Mock::default();
    fake.os.missing_mic = true;
    let mut profile = fixture::live();
    profile.on_error = OnError::Stop;
    let step = profile
        .add(Direction::Launch, Action::Delay { ms: 345 })
        .unwrap();
    let mut ui = Ui::open(cx, vec![profile], fake.clone());
    ui.click("launch");
    ui.wait("run-status", "Finished with 1 error");
    assert_eq!(fake.os.drain(), ["Playback hp", "Recording usb"]);
    assert!(ui.frame(
        |w, _| w.find(SharedString::from(format!("state-{step}"))).label() == Some("Not run")
    ));
    ui.click("policy");
    ui.click("save");
    ui.click("launch");
    ui.wait("run-status", "Finished with 1 error");
    assert_eq!(fake.os.drain().last().unwrap(), "wait 345");
}
