use crate::{
    backend::{Native, Platform, Request},
    set_studio_theme,
};
use gpui_kit::{
    AppContext, Context, Entity, FocusHandle, ScrollHandle, SharedString, Window,
    component::{ThemeMode, input::InputState},
};
use launchy_core::{Direction, Event, OnError, Origin, Outcome, Profile, Uuid};
use launchy_store::{Config, Error, Store, Theme};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[path = "editor.rs"]
mod editor;
#[path = "panel.rs"]
mod panel;
#[path = "view.rs"]
mod view;
use editor::Editor;

#[derive(Clone, Copy)]
enum Cmd {
    Profiles,
    Select(Uuid),
    New,
    Copy,
    Rename,
    Delete,
    Policy,
    Theme,
    Tab(Direction),
    Run(Direction),
    Skip(Uuid),
    Menu(Uuid),
    Edit(Option<Uuid>),
    Remove(Uuid),
    Move(Uuid, usize),
    Restore(Uuid),
    Save,
    Discard,
    Cancel,
    Confirm,
    Retry,
    Close,
}

enum Panel {
    Name(Cmd, Entity<InputState>),
    Delete,
    Restore(Uuid),
    Leave(Cmd),
    Step(Box<Editor>),
}

pub struct Studio {
    store: Result<Store, String>,
    platform: Arc<dyn Platform>,
    saved: Config,
    draft: Config,
    selected: Option<Uuid>,
    direction: Direction,
    skips: HashMap<(Uuid, Direction), HashSet<Uuid>>,
    busy: bool,
    loading: bool,
    unavailable: bool,
    conflict: bool,
    error: Option<String>,
    status: String,
    active: Option<Uuid>,
    outcomes: HashMap<Uuid, Outcome>,
    panel: Option<Panel>,
    suspended: Option<(Panel, Option<FocusHandle>)>,
    buttons: std::cell::RefCell<HashMap<SharedString, FocusHandle>>,
    profiles_open: bool,
    menu: Option<Uuid>,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    scroll: ScrollHandle,
}

impl Studio {
    pub fn native(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(
            Store::local().map_err(|e| e.to_string()),
            Arc::new(Native),
            window,
            cx,
        )
    }

    pub fn new(
        store: Result<Store, String>,
        platform: Arc<dyn Platform>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            store,
            platform,
            saved: Config::default(),
            draft: Config::default(),
            selected: None,
            direction: Direction::Launch,
            skips: HashMap::new(),
            busy: false,
            loading: false,
            unavailable: false,
            conflict: false,
            error: None,
            status: String::new(),
            active: None,
            outcomes: HashMap::new(),
            panel: None,
            suspended: None,
            buttons: Default::default(),
            profiles_open: false,
            menu: None,
            focus: cx.focus_handle(),
            previous: None,
            scroll: ScrollHandle::new(),
        };
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |w, cx| {
            weak.update(cx, |this, cx| {
                if this.busy || this.loading || this.panel.is_some() || this.dirty() {
                    this.dispatch(Cmd::Close, w, cx);
                    false
                } else {
                    true
                }
            })
            .unwrap_or(true)
        });
        window.focus(&this.focus, cx);
        this.load(cx);
        this
    }

    fn current(&self) -> Option<&Profile> {
        self.draft
            .profiles
            .iter()
            .find(|p| Some(p.id) == self.selected)
    }
    fn selected_mut(&mut self) -> &mut Profile {
        self.draft
            .profiles
            .iter_mut()
            .find(|p| Some(p.id) == self.selected)
            .expect("selected profile")
    }
    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.panel = None;
        self.error = None;
        w.focus(self.previous.take().as_ref().unwrap_or(&self.focus), cx);
    }
    fn focus_button(&self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let button = self.buttons.borrow().get(id).cloned();
        w.focus(button.as_ref().unwrap_or(&self.focus), cx);
    }
    fn dispatch(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.busy || self.loading {
            if matches!(cmd, Cmd::Close) {
                self.error = Some(
                    "Please wait for the current operation to finish before closing Launchy."
                        .into(),
                );
            }
            return;
        }
        if self.unavailable && !matches!(cmd, Cmd::Retry | Cmd::Close) {
            return;
        }
        if self.panel.is_some() {
            match cmd {
                Cmd::Cancel if self.suspended.is_some() => {
                    let (panel, focus) = self.suspended.take().unwrap();
                    self.panel = Some(panel);
                    self.error = None;
                    w.focus(focus.as_ref().unwrap_or(&self.focus), cx);
                }
                Cmd::Cancel => self.dismiss(w, cx),
                Cmd::Close => {
                    if matches!(self.panel, Some(Panel::Step(_) | Panel::Name(..))) {
                        self.suspended = self.panel.take().map(|panel| (panel, w.focused(cx)));
                        self.panel = Some(Panel::Leave(Cmd::Close));
                        w.focus(&self.focus, cx);
                    } else {
                        self.error = Some("Finish or cancel editing before closing Launchy.".into())
                    }
                }
                Cmd::Save if matches!(self.panel, Some(Panel::Delete | Panel::Restore(_))) => {}
                Cmd::Confirm | Cmd::Save | Cmd::Discard => {
                    if let Some(Panel::Leave(next)) = self.panel {
                        if let Some((panel, focus)) = self.suspended.take()
                            && !matches!(cmd, Cmd::Discard)
                        {
                            self.panel = Some(panel);
                            if let Err(error) = self.apply(cx) {
                                self.error = Some(error);
                                w.focus(focus.as_ref().unwrap_or(&self.focus), cx);
                                return;
                            }
                        }
                        self.dismiss(w, cx);
                        if matches!(cmd, Cmd::Discard) {
                            let source = self.selected;
                            self.replace(self.saved.clone(), cx);
                            if !matches!(next, Cmd::Copy) || self.selected == source {
                                self.dispatch(next, w, cx);
                            }
                        } else {
                            self.save(Some(next), w, cx);
                        }
                    } else if !matches!(cmd, Cmd::Discard) {
                        if let Err(e) = self.apply(cx) {
                            self.error = Some(e);
                            return;
                        }
                        let deleted = matches!(self.panel, Some(Panel::Delete));
                        self.dismiss(w, cx);
                        if deleted {
                            self.focus_button("new-profile", w, cx);
                        }
                        self.save(None, w, cx);
                    }
                }
                _ => {}
            }
            return;
        }
        self.error = None;
        self.previous = w.focused(cx);
        let old_menu = self.menu.take();
        if self.dirty()
            && matches!(
                cmd,
                Cmd::Close | Cmd::New | Cmd::Copy | Cmd::Select(_) | Cmd::Retry
            )
        {
            self.panel = Some(Panel::Leave(cmd));
            w.focus(&self.focus, cx);
            return;
        }
        let dir = self.direction;
        match cmd {
            Cmd::New | Cmd::Copy | Cmd::Rename => {
                let name = match cmd {
                    Cmd::Rename => self.current().unwrap().name.clone(),
                    Cmd::Copy => format!("{} copy", self.current().unwrap().name),
                    _ => String::new(),
                };
                let field = cx.new(|cx| {
                    InputState::new(w, cx)
                        .default_value(name)
                        .placeholder("Profile name")
                });
                field.update(cx, |input, cx| input.focus(w, cx));
                self.profiles_open = false;
                self.panel = Some(Panel::Name(cmd, field));
            }
            Cmd::Profiles => self.profiles_open = !self.profiles_open,
            Cmd::Menu(id) => {
                self.menu = (old_menu != Some(id)).then_some(id);
                self.focus_button(&format!("menu-{id}"), w, cx);
                if let Some(i) = self
                    .current()
                    .and_then(|p| p.steps(dir).iter().position(|s| s.id == id))
                {
                    self.scroll.scroll_to_item(i);
                }
            }
            Cmd::Select(id) => {
                self.selected = Some(id);
                self.direction = Direction::Launch;
                self.profiles_open = false;
                self.outcomes.clear();
                self.status.clear();
                self.scroll.set_offset(Default::default());
            }
            Cmd::Delete => {
                self.panel = Some(Panel::Delete);
                w.focus(&self.focus, cx);
            }
            Cmd::Policy => {
                let profile = self.selected_mut();
                profile.on_error = match profile.on_error {
                    OnError::Stop => OnError::Continue,
                    OnError::Continue => OnError::Stop,
                };
            }
            Cmd::Theme => {
                self.draft.settings.theme = match self.draft.settings.theme {
                    Theme::Dark => Theme::Light,
                    Theme::Light => Theme::Dark,
                };
                self.sync_theme(cx);
                if self.draft.profiles == self.saved.profiles {
                    self.save(None, w, cx);
                }
            }
            Cmd::Tab(dir) => {
                self.direction = dir;
                self.scroll.set_offset(Default::default());
            }
            Cmd::Run(dir) => self.run(dir, cx),
            Cmd::Skip(id) => {
                let set = self.skips.entry((self.selected.unwrap(), dir)).or_default();
                if !set.insert(id) {
                    set.remove(&id);
                }
            }
            Cmd::Edit(id) => {
                let action = id
                    .and_then(|id| self.current()?.steps(dir).iter().find(|s| s.id == id))
                    .map(|s| s.action.clone());
                self.panel = Some(Panel::Step(Box::new(Editor::new(id, action, w, cx))));
                self.refresh(cx);
            }
            Cmd::Remove(id) => {
                let index = self
                    .current()
                    .unwrap()
                    .steps(dir)
                    .iter()
                    .position(|s| s.id == id);
                if let Err(e) = self.selected_mut().remove(dir, id) {
                    self.error = Some(e.to_string());
                } else if let Some(index) = index {
                    let steps = self.current().unwrap().steps(dir);
                    if let Some(step) = steps.get(index).or_else(|| steps.last()) {
                        self.focus_button(&format!("menu-{}", step.id), w, cx);
                    } else {
                        self.focus_button("add-step", w, cx);
                    }
                }
            }
            Cmd::Move(id, index) => {
                if let Err(e) = self.selected_mut().move_to(dir, id, index) {
                    self.error = Some(e.to_string());
                } else {
                    self.focus_button(&format!("menu-{id}"), w, cx);
                    self.scroll.scroll_to_item(index);
                }
            }
            Cmd::Restore(id) => {
                if self
                    .current()
                    .unwrap()
                    .shutdown
                    .iter()
                    .any(|s| s.origin == Origin::Edited(id))
                {
                    self.panel = Some(Panel::Restore(id));
                    w.focus(&self.focus, cx);
                } else if let Err(e) = self.selected_mut().restore(id, false) {
                    self.error = Some(e.to_string());
                }
            }
            Cmd::Save => {
                if self.dirty() {
                    self.save(None, w, cx);
                }
            }
            Cmd::Discard => self.replace(self.saved.clone(), cx),
            Cmd::Cancel => {
                if let Some(id) = old_menu {
                    self.focus_button(&format!("menu-{id}"), w, cx);
                } else if self.profiles_open {
                    self.profiles_open = false;
                    self.focus_button("profiles", w, cx);
                }
            }
            Cmd::Retry => self.load(cx),
            Cmd::Close => w.remove_window(),
            Cmd::Confirm => {}
        }
    }
    fn apply(&mut self, cx: &Context<Self>) -> Result<(), String> {
        let dir = self.direction;
        match self.panel.as_ref().unwrap() {
            Panel::Name(cmd, field) => {
                let name = field.read(cx).value();
                if matches!(cmd, Cmd::Rename) {
                    return self
                        .selected_mut()
                        .rename(name.as_ref())
                        .map_err(|e| e.to_string());
                }
                let p = if matches!(cmd, Cmd::Copy) {
                    self.current().unwrap().duplicate(name.as_ref())
                } else {
                    Profile::new(name.as_ref())
                }
                .map_err(|e| e.to_string())?;
                self.selected = Some(p.id);
                self.direction = Direction::Launch;
                self.draft.profiles.push(p);
            }
            Panel::Delete => {
                self.draft.profiles.retain(|p| Some(p.id) != self.selected);
                self.selected = self.draft.profiles.first().map(|p| p.id);
            }
            Panel::Restore(id) => {
                let id = *id;
                self.selected_mut()
                    .restore(id, true)
                    .map_err(|e| e.to_string())?;
            }
            Panel::Step(editor) => {
                let action = editor.action(cx)?;
                if let Some(id) = editor.id {
                    self.selected_mut()
                        .edit(dir, id, action)
                        .map_err(|e| e.to_string())?;
                } else {
                    self.selected_mut()
                        .add(dir, action)
                        .map_err(|e| e.to_string())?;
                }
            }
            Panel::Leave(_) => unreachable!(),
        }
        Ok(())
    }
    fn dirty(&self) -> bool {
        self.saved != self.draft
    }
    fn sync_theme(&self, cx: &mut Context<Self>) {
        set_studio_theme(
            match self.draft.settings.theme {
                Theme::Light => ThemeMode::Light,
                Theme::Dark => ThemeMode::Dark,
            },
            cx,
        );
    }
    fn replace(&mut self, config: Config, cx: &mut Context<Self>) {
        self.saved = config.clone();
        self.draft = config;
        if self.current().is_none() {
            self.selected = self.draft.profiles.first().map(|p| p.id);
        }
        self.skips.retain(|(id, dir), set| {
            if let Some(p) = self.draft.profiles.iter().find(|p| p.id == *id) {
                set.retain(|step| p.steps(*dir).iter().any(|s| s.id == *step));
            } else {
                return false;
            }
            !set.is_empty()
        });
        self.conflict = false;
        self.error = None;
        self.status.clear();
        self.outcomes.clear();
        self.sync_theme(cx);
    }
    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        let store = self.store.clone();
        let task = cx.background_executor().spawn(async move {
            let store = store?;
            store
                .load()
                .map_err(|e| format!("{} · {e}", store.path().display()))
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(config) => {
                        this.unavailable = false;
                        this.replace(config, cx);
                    }
                    Err(error) => {
                        this.unavailable = !this.dirty();
                        this.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn save(&mut self, then: Option<Cmd>, window: &Window, cx: &mut Context<Self>) {
        let Ok(store) = self.store.clone() else {
            return;
        };
        self.loading = true;
        let draft = self.draft.clone();
        let task = cx
            .background_executor()
            .spawn(async move { store.save(&draft) });
        cx.spawn_in(window, async move |weak, cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| {
                weak.update(cx, |this, cx| {
                    this.loading = false;
                    match result {
                        Ok(config) => {
                            this.replace(config, cx);
                            if let Some(cmd) = then {
                                this.dispatch(cmd, window, cx);
                            }
                        }
                        Err(e) => this.store_error(e),
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }
    fn store_error(&mut self, e: Error) {
        self.conflict = matches!(e, Error::Conflict);
        self.error = Some(e.to_string());
    }
    fn run(&mut self, direction: Direction, cx: &mut Context<Self>) {
        let (Some(profile), Ok(store)) = (self.selected, self.store.clone()) else {
            return;
        };
        if self.dirty() {
            self.error = Some("Save or discard your changes before running this profile.".into());
            return;
        }
        self.busy = true;
        self.profiles_open = false;
        self.status = "Starting…".into();
        let platform = self.platform.clone();
        let request = Request {
            profile,
            direction,
            revision: self.saved.revision,
            skip: self
                .skips
                .get(&(profile, direction))
                .cloned()
                .unwrap_or_default(),
        };
        let (send, recv) = async_channel::unbounded();
        // A profile may wait for an hour per step. Keep the GPUI executor
        // available for rendering and IO and give COM a fresh worker thread.
        let (done, result) = async_channel::bounded(1);
        if let Err(error) = std::thread::Builder::new()
            .name("profile".into())
            .spawn(move || {
                let report = request.execute(&store, platform.as_ref(), &mut |event| {
                    let _ = send.try_send(event);
                });
                let _ = done.try_send(report);
            })
        {
            self.busy = false;
            self.status.clear();
            self.error = Some(format!("Could not start the profile worker: {error}"));
            return;
        }
        cx.spawn(async move |weak, cx| {
            let mut finished = None;
            while let Ok(event) = recv.recv().await {
                // Publish completion together with unlocking the controls,
                // after the worker has returned and released run.lock.
                if matches!(event, Event::RunFinished { .. }) {
                    finished = Some(event);
                    continue;
                }
                if weak
                    .update(cx, |this, cx| {
                        this.event(event);
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = result.recv().await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                this.active = None;
                this.error = None;
                match result {
                    Ok(Ok(_)) => this.event(finished.expect("successful run has a final event")),
                    Ok(Err(e)) => {
                        this.status.clear();
                        this.store_error(e);
                    }
                    Err(_) => {
                        this.status.clear();
                        this.error = Some("The profile worker stopped unexpectedly. Check your apps and sound settings.".into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn event(&mut self, event: Event) {
        match event {
            Event::RunStarted {
                profile, direction, ..
            } => {
                self.direction = direction;
                self.skips.remove(&(profile, direction));
                self.outcomes.clear();
            }
            Event::StepStarted { step, .. } => {
                self.active = Some(step);
                let steps = self.current().unwrap().steps(self.direction);
                if let Some(i) = steps.iter().position(|s| s.id == step) {
                    self.scroll.scroll_to_item(i);
                    self.status = format!(
                        "Step {} of {} · {}",
                        i + 1,
                        steps.len(),
                        view::progress(&steps[i].action)
                    );
                }
            }
            Event::StepFinished { step, outcome, .. } => {
                self.outcomes.insert(step, outcome);
            }
            Event::RunFinished { errors, .. } => {
                self.active = None;
                if let Some(i) = self
                    .current()
                    .unwrap()
                    .steps(self.direction)
                    .iter()
                    .position(|s| matches!(self.outcomes.get(&s.id), Some(Outcome::Failed(_))))
                {
                    self.scroll.scroll_to_item(i);
                }
                self.status = match errors {
                    0 => format!(
                        "{:?} completed · {} step{}",
                        self.direction,
                        self.outcomes.len(),
                        if self.outcomes.len() == 1 { "" } else { "s" }
                    ),
                    1 => "Finished with 1 error".into(),
                    _ => format!("Finished with {errors} errors"),
                };
            }
        }
    }
}
