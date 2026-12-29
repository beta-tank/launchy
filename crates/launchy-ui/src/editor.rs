use super::{Panel, Studio};
use crate::backend;
use gpui_kit::{
    AnyElement, AppContext, Context, Div, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, TestSupportExt, Window,
    base::TestTextExt,
    component::{
        ActiveTheme, Disableable, Selectable,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::FluentBuilder,
};
use launchy_core::{Action, Endpoint, Flow, IfRunning, Uuid, Wait, validate_path};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    StartApp,
    CloseApp,
    Delay,
    Playback,
    Recording,
}

impl Kind {
    fn uses_path(self) -> bool {
        matches!(self, Self::StartApp | Self::CloseApp)
    }

    fn flow(self) -> Option<Flow> {
        match self {
            Self::Playback => Some(Flow::Playback),
            Self::Recording => Some(Flow::Recording),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WaitKind {
    None,
    Delay,
    Window,
}

#[derive(Clone, Copy)]
enum Change {
    Kind(Kind),
    IfRunning(IfRunning),
    Wait(WaitKind),
}

#[derive(Default)]
struct Discovery {
    pending: Option<Uuid>,
    items: Option<Vec<Endpoint>>,
    error: Option<String>,
}

struct DeviceDraft {
    selected: Option<Endpoint>,
    volume: Entity<InputState>,
}

pub(super) struct Editor {
    pub(super) id: Option<Uuid>,
    session: Uuid,
    focus: FocusHandle,
    kind: Kind,
    path: Entity<InputState>,
    delay: Entity<InputState>,
    wait_delay: Entity<InputState>,
    window_timeout: Entity<InputState>,
    if_running: IfRunning,
    wait: WaitKind,
    playback: DeviceDraft,
    recording: DeviceDraft,
    discovery: Discovery,
    browsing: Option<Uuid>,
    browse_error: Option<String>,
    _path_edits: Subscription,
}

impl Editor {
    pub(super) fn new(
        id: Option<Uuid>,
        action: Option<Action>,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut path = String::new();
        let mut delay = 2_000;
        let mut wait_delay = 2_000;
        let mut window_timeout = 30_000;
        let mut if_running = IfRunning::Skip;
        let mut wait = WaitKind::None;
        let mut playback = None;
        let mut recording = None;
        let mut playback_volume = None;
        let mut recording_volume = None;
        let kind = match action {
            None => Kind::StartApp,
            Some(Action::StartApp {
                path: value,
                if_running: policy,
                wait: existing_wait,
            }) => {
                path = value;
                if_running = policy;
                wait = match existing_wait {
                    Wait::None => WaitKind::None,
                    Wait::Delay(ms) => {
                        wait_delay = ms;
                        WaitKind::Delay
                    }
                    Wait::Window(ms) => {
                        window_timeout = ms;
                        WaitKind::Window
                    }
                };
                Kind::StartApp
            }
            Some(Action::CloseApp { path: value }) => {
                path = value;
                Kind::CloseApp
            }
            Some(Action::Delay { ms }) => {
                delay = ms;
                Kind::Delay
            }
            Some(Action::SetPlayback {
                endpoint_id,
                label,
                volume_percent,
            }) => {
                playback_volume = volume_percent;
                playback = Some(Endpoint {
                    id: endpoint_id,
                    label,
                });
                Kind::Playback
            }
            Some(Action::SetRecording {
                endpoint_id,
                label,
                volume_percent,
            }) => {
                recording_volume = volume_percent;
                recording = Some(Endpoint {
                    id: endpoint_id,
                    label,
                });
                Kind::Recording
            }
        };
        let mut input = |value, placeholder| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(value)
                    .placeholder(placeholder)
            })
        };
        let path = input(path, r"C:\Apps\Example.exe");
        let delay = input(delay.to_string(), "2000");
        let wait_delay = input(wait_delay.to_string(), "2000");
        let window_timeout = input(window_timeout.to_string(), "30000");
        let mut device = |selected, percent: Option<u8>| DeviceDraft {
            selected,
            volume: input(
                percent.map(|v| v.to_string()).unwrap_or_default(),
                "Keep current volume",
            ),
        };
        let playback = device(playback, playback_volume);
        let recording = device(recording, recording_volume);
        let focus = cx.focus_handle();
        if kind.uses_path() {
            path.update(cx, |field, cx| field.focus(window, cx));
        } else if kind == Kind::Delay {
            delay.update(cx, |field, cx| field.focus(window, cx));
        } else {
            window.focus(&focus, cx);
        }
        let session = Uuid::new_v4();
        let path_edits = cx.subscribe(&path, move |this, _, event, cx| {
            if let Some(editor) = this.editor_mut()
                && editor.session == session
                && matches!(event, InputEvent::Change)
            {
                editor.browsing = None;
                editor.browse_error = None;
                this.error = None;
                cx.notify();
            }
        });
        Self {
            id,
            session,
            focus,
            kind,
            path,
            delay,
            wait_delay,
            window_timeout,
            if_running,
            wait,
            playback,
            recording,
            discovery: Discovery::default(),
            browsing: None,
            browse_error: None,
            _path_edits: path_edits,
        }
    }

    pub(super) fn action(&self, cx: &Context<Studio>) -> Result<Action, String> {
        fn milliseconds(input: &Entity<InputState>, cx: &Context<Studio>) -> Result<u32, String> {
            input
                .read(cx)
                .value()
                .trim()
                .parse()
                .map_err(|_| "Enter a whole number of milliseconds.".into())
        }

        match self.kind {
            Kind::StartApp | Kind::CloseApp => {
                let path = self.path.read(cx).value().to_string();
                validate_path(&path).map_err(|e| e.to_string())?;
                if self.kind == Kind::CloseApp {
                    return Ok(Action::CloseApp { path });
                }
                let wait = match self.wait {
                    WaitKind::None => Wait::None,
                    WaitKind::Delay => Wait::Delay(milliseconds(&self.wait_delay, cx)?),
                    WaitKind::Window => Wait::Window(milliseconds(&self.window_timeout, cx)?),
                };
                Ok(Action::StartApp {
                    path,
                    if_running: self.if_running,
                    wait,
                })
            }
            Kind::Delay => Ok(Action::Delay {
                ms: milliseconds(&self.delay, cx)?,
            }),
            Kind::Playback | Kind::Recording => {
                let flow = self.kind.flow().expect("audio step has a direction");
                let device = self.device(flow);
                let Endpoint { id, label } = device
                    .selected
                    .as_ref()
                    .ok_or("Choose an audio device.")?
                    .clone();
                let value = device.volume.read(cx).value();
                let volume_percent =
                    match value.trim() {
                        "" => None,
                        text => Some(text.parse::<u8>().ok().filter(|v| *v <= 100).ok_or(
                            "Enter a whole number from 0 to 100 or leave the volume blank.",
                        )?),
                    };
                Ok(match flow {
                    Flow::Playback => Action::SetPlayback {
                        endpoint_id: id,
                        label,
                        volume_percent,
                    },
                    Flow::Recording => Action::SetRecording {
                        endpoint_id: id,
                        label,
                        volume_percent,
                    },
                })
            }
        }
    }

    fn device(&self, flow: Flow) -> &DeviceDraft {
        match flow {
            Flow::Playback => &self.playback,
            Flow::Recording => &self.recording,
        }
    }

    fn set_path(&mut self, path: String, window: &mut Window, cx: &mut Context<Studio>) {
        self.browsing = None;
        self.browse_error = None;
        self.path
            .update(cx, |field, cx| field.set_value(path, window, cx));
    }
}

impl Studio {
    fn editor_mut(&mut self) -> Option<&mut Editor> {
        // A reply can arrive while the close confirmation covers this editor.
        match (&mut self.panel, &mut self.suspended) {
            (Some(Panel::Step(editor)), _) | (_, Some((Panel::Step(editor), _))) => Some(editor),
            _ => None,
        }
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor_mut() else {
            return;
        };
        let kind = editor.kind;
        if kind == Kind::Delay {
            return;
        }
        let request = Uuid::new_v4();
        editor.discovery.pending = Some(request);
        editor.discovery.error = None;
        cx.notify();

        let platform = self.platform.clone();
        let task = cx.background_executor().spawn(async move {
            let mut items = backend::options(platform.as_ref(), kind.flow())?;
            if kind.uses_path() {
                items.retain(|item| validate_path(&item.id).is_ok());
            } else {
                items.retain(|item| !item.id.trim().is_empty());
                for item in &mut items {
                    if item.label.trim().is_empty() {
                        item.label = "Unnamed device".into();
                    }
                }
            }
            items.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.id.cmp(&b.id)));
            Ok::<_, String>(items)
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |this, cx| {
                let Some(editor) = this.editor_mut() else {
                    return;
                };
                if editor.discovery.pending != Some(request) {
                    return;
                }
                editor.discovery.pending = None;
                match result {
                    Ok(items) => editor.discovery.items = Some(items),
                    Err(error) => editor.discovery.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor_mut() else {
            return;
        };
        if !editor.kind.uses_path() || editor.browsing.is_some() {
            return;
        }
        let request = Uuid::new_v4();
        let previous_path = editor.path.read(cx).value();
        editor.browsing = Some(request);
        editor.browse_error = None;
        cx.notify();

        let injected = self.platform.browse_result();
        let prompt = injected.is_none().then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Choose an executable (.exe)".into()),
            })
        });
        cx.spawn_in(window, async move |weak, cx| {
            let result = if let Some(prompt) = prompt {
                match prompt.await {
                    Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
                    Ok(Err(error)) => Err(format!("Could not open the file picker: {error}")),
                    Err(_) => {
                        Err("The file picker closed without returning a result. Try again.".into())
                    }
                }
            } else {
                Ok(injected.flatten())
            }
            .and_then(|path| path.map(validate_browsed_path).transpose());

            let _ = cx.update(|window, cx| {
                weak.update(cx, |this, cx| {
                    let Some(editor) = this.editor_mut() else {
                        return;
                    };
                    if editor.browsing != Some(request) {
                        return;
                    }
                    editor.browsing = None;
                    if editor.path.read(cx).value() == previous_path {
                        match result {
                            Ok(Some(path)) => {
                                editor.set_path(path, window, cx);
                                this.error = None;
                            }
                            Ok(None) => {}
                            Err(error) => editor.browse_error = Some(error),
                        }
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }

    pub(super) fn render_editor(&self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(Panel::Step(editor)) = &self.panel else {
            unreachable!("the step panel owns the editor");
        };
        let session = editor.session;
        let types = [
            ("editor-start-app", "Open app", Kind::StartApp),
            ("editor-close-app", "Close app", Kind::CloseApp),
            ("editor-delay", "Wait", Kind::Delay),
            ("editor-playback", "Set playback device", Kind::Playback),
            ("editor-recording", "Set recording device", Kind::Recording),
        ];
        let mut content = column()
            .id(format!("step-editor-{}", editor.id.unwrap_or(session)))
            .track_focus(&editor.focus)
            .gap_4()
            .child(
                column()
                    .child("Step type")
                    .child(buttons().children(types.map(|(id, label, kind)| {
                        choice(
                            id,
                            label,
                            editor.kind == kind,
                            Change::Kind(kind),
                            session,
                            cx,
                        )
                    }))),
            );
        match editor.kind {
            Kind::StartApp | Kind::CloseApp => {
                content =
                    content.child(
                        column()
                            .child("Executable path")
                            .child(
                                buttons()
                                    .child(
                                        Input::new(&editor.path)
                                            .id("editor-path")
                                            .accessibility_id("editor-path")
                                            .aria_label("Executable path")
                                            .flex_1()
                                            .min_w_0(),
                                    )
                                    .child(
                                        Button::new("editor-browse")
                                            .outline()
                                            .label("Browse…")
                                            .disabled(editor.browsing.is_some())
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if this
                                                    .editor_mut()
                                                    .is_some_and(|e| e.session == session)
                                                {
                                                    this.browse(window, cx);
                                                }
                                            })),
                                    ),
                            )
                            .children(editor.browse_error.as_ref().map(|error| {
                                status("editor-browse-error", error.clone(), true, cx)
                            })),
                    );
                if editor.kind == Kind::CloseApp {
                    content = content.child(
                        div().text_sm().text_color(cx.theme().muted_foreground).child(
                            "Closes all matching instances, including apps you opened yourself.",
                        ),
                    );
                } else {
                    content = content.child(render_start_settings(editor, cx));
                }
                content = content.child(render_discovery(editor, cx));
            }
            Kind::Delay => {
                content = content.child(number_field(
                    "editor-delay-ms",
                    "Delay (ms)",
                    &editor.delay,
                    "1–3,600,000 ms",
                    cx,
                ));
            }
            Kind::Playback | Kind::Recording => {
                let flow = editor.kind.flow().expect("audio step has a direction");
                content = content
                    .child(render_device_selection(editor, flow, cx))
                    .child(
                        buttons().child("Device volume (0–100%)").child(
                            Input::new(&editor.device(flow).volume)
                                .id("editor-volume")
                                .accessibility_id("editor-volume")
                                .aria_label("Device volume in percent, optional")
                                .flex_1()
                                .min_w_0(),
                        ),
                    )
                    .child(render_discovery(editor, cx));
            }
        }
        content.into_any_element()
    }
}

fn validate_browsed_path(path: PathBuf) -> Result<String, String> {
    let path = path
        .into_os_string()
        .into_string()
        .map_err(|_| "Choose an executable with a valid Unicode path.".to_string())?;
    validate_path(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

fn render_device_selection(editor: &Editor, flow: Flow, cx: &Context<Studio>) -> AnyElement {
    let (text, unavailable) = match &editor.device(flow).selected {
        Some(device) => {
            let label = if device.label.trim().is_empty() {
                "Unnamed device"
            } else {
                &device.label
            };
            match &editor.discovery.items {
                None => (format!("Selected: {label}"), false),
                Some(items) => match items.iter().position(|item| item.id == device.id) {
                    Some(index) => (
                        format!("Selected: {}", item_label(items, index, false)),
                        false,
                    ),
                    None => (
                        format!("{label} is unavailable. Reconnect it or choose another device."),
                        true,
                    ),
                },
            }
        }
        None => ("Choose a device from the list below.".into(), false),
    };
    status("editor-selection", text, unavailable, cx)
}

fn column() -> Div {
    div().flex().flex_col().gap_2()
}

fn buttons() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn status(id: &'static str, text: String, error: bool, cx: &Context<Studio>) -> AnyElement {
    let theme = cx.theme();
    let text = SharedString::from(text);
    div()
        .id(id)
        .role(Role::Status)
        .test_support()
        .aria_label(text.clone())
        .text_sm()
        .text_color(if error {
            theme.danger
        } else {
            theme.muted_foreground
        })
        .child(text.clone().test_text(text))
        .into_any_element()
}

fn choice(
    id: &'static str,
    label: &'static str,
    selected: bool,
    change: Change,
    session: Uuid,
    cx: &Context<Studio>,
) -> Button {
    Button::new(id)
        .outline()
        .label(label)
        .selected(selected)
        .aria_selected(selected)
        .when(selected, |button| highlighted(button, cx))
        .on_click(cx.listener(move |this, _, w, cx| {
            let Some(editor) = this.editor_mut() else {
                return;
            };
            if editor.session != session {
                return;
            }
            match change {
                Change::Kind(kind) if editor.kind != kind => {
                    // The previous input may disappear when the step type changes.
                    w.focus(&editor.focus, cx);
                    editor.kind = kind;
                    editor.discovery = Discovery::default();
                    editor.browsing = None;
                    editor.browse_error = None;
                    this.refresh(cx);
                }
                Change::Kind(_) => return,
                Change::IfRunning(value) => editor.if_running = value,
                Change::Wait(value) => editor.wait = value,
            }
            this.error = None;
            cx.notify();
        }))
}

fn highlighted(button: Button, cx: &Context<Studio>) -> Button {
    let t = cx.theme();
    button
        .bg(t.popover.blend(t.primary.opacity(0.1)))
        .text_color(t.primary)
        .border_1()
        .border_color(t.primary)
}

fn number_field(
    id: &'static str,
    label: &'static str,
    field: &Entity<InputState>,
    range: &'static str,
    cx: &Context<Studio>,
) -> Div {
    column()
        .child(label)
        .child(
            Input::new(field)
                .id(id)
                .accessibility_id(id)
                .aria_label(label),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(range),
        )
}

fn render_start_settings(editor: &Editor, cx: &Context<Studio>) -> Div {
    let running = [
        ("editor-skip-running", "Skip opening", IfRunning::Skip),
        (
            "editor-start-another",
            "Start another",
            IfRunning::StartAnother,
        ),
    ];
    let waits = [
        ("editor-wait-none", "No wait", WaitKind::None),
        ("editor-wait-delay", "Fixed delay", WaitKind::Delay),
        ("editor-wait-window", "Wait for window", WaitKind::Window),
    ];
    let mut settings = column()
        .gap_4()
        .child(
            column()
                .child("If already running")
                .child(buttons().children(running.map(|(id, label, value)| {
                    choice(
                        id,
                        label,
                        editor.if_running == value,
                        Change::IfRunning(value),
                        editor.session,
                        cx,
                    )
                }))),
        )
        .child(
            column()
                .child("After opening")
                .child(buttons().children(waits.map(|(id, label, value)| {
                    choice(
                        id,
                        label,
                        editor.wait == value,
                        Change::Wait(value),
                        editor.session,
                        cx,
                    )
                }))),
        );
    let time = match editor.wait {
        WaitKind::None => return settings,
        WaitKind::Delay => number_field(
            "editor-wait-delay-ms",
            "Wait duration (ms)",
            &editor.wait_delay,
            "1–3,600,000 ms",
            cx,
        ),
        WaitKind::Window => number_field(
            "editor-window-timeout-ms",
            "Window timeout (ms)",
            &editor.window_timeout,
            "1,000–300,000 ms",
            cx,
        ),
    };
    settings = settings.child(time);
    settings
}

fn render_discovery(editor: &Editor, cx: &Context<Studio>) -> Div {
    let discovery = &editor.discovery;
    let apps = editor.kind.uses_path();
    let flow = editor.kind.flow();
    let session = editor.session;
    let kind = editor.kind;
    let items = discovery.items.as_deref().unwrap_or_default();
    let title = match flow {
        None => "Running apps",
        Some(Flow::Playback) => "Playback devices",
        Some(Flow::Recording) => "Recording devices",
    };
    let pending = discovery.pending.is_some();
    let message = if pending {
        Some(
            if apps {
                "Loading running apps…"
            } else {
                "Loading devices…"
            }
            .into(),
        )
    } else if let Some(error) = &discovery.error {
        Some(format!("Could not list {}. {error}", title.to_lowercase()))
    } else if items.is_empty() {
        Some(
            match flow {
                None => "No running apps found. Browse or enter an executable path.",
                Some(Flow::Playback) => "No playback devices found. Connect a device and refresh.",
                Some(Flow::Recording) => {
                    "No recording devices found. Connect a device and refresh."
                }
            }
            .into(),
        )
    } else {
        None
    };
    let chosen_path = editor.path.read(cx).value();
    let chosen = flow.and_then(|flow| editor.device(flow).selected.as_ref());
    column()
        .child(
            buttons().child(div().flex_1().child(title)).child(
                Button::new("editor-refresh")
                    .ghost()
                    .label(if discovery.error.is_some() {
                        "Retry"
                    } else {
                        "Refresh"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.editor_mut().is_some_and(|e| e.session == session) {
                            this.refresh(cx);
                        }
                    })),
            ),
        )
        .children(message.map(|message| {
            status(
                "editor-discovery-status",
                message,
                discovery.error.is_some(),
                cx,
            )
        }))
        .children(items.iter().enumerate().map(|(index, item)| {
            let item_id = &item.id;
            let selected = if apps {
                chosen_path.as_ref() == item_id.as_str()
            } else {
                chosen.is_some_and(|chosen| chosen.id == *item_id)
            };
            let key = if apps { "editor-app" } else { "editor-device" };
            let button = Button::new(SharedString::from(format!("{key}-{item_id}")))
                .ghost()
                .w_full()
                .label(item_label(items, index, apps))
                .selected(selected)
                .aria_selected(selected)
                .when(selected, |button| highlighted(button, cx));
            let button = if apps {
                button.tooltip(item_id.clone())
            } else {
                button
            };
            let item = item.clone();
            button.on_click(cx.listener(move |this, _, window, cx| {
                let Some(editor) = this.editor_mut() else {
                    return;
                };
                if editor.session != session || editor.kind != kind {
                    return;
                }
                match flow {
                    None => editor.set_path(item.id.clone(), window, cx),
                    Some(Flow::Playback) => editor.playback.selected = Some(item.clone()),
                    Some(Flow::Recording) => editor.recording.selected = Some(item.clone()),
                }
                this.error = None;
                cx.notify();
            }))
        }))
}

fn item_label(items: &[Endpoint], index: usize, apps: bool) -> String {
    let item = &items[index];
    let label = &item.label;
    let first = items.partition_point(|other| other.label < item.label);
    let last = items.partition_point(|other| other.label <= item.label);
    if last - first == 1 {
        label.clone()
    } else if apps {
        let path = &item.id;
        let len = path.chars().count();
        if len > 44 {
            let start: String = path.chars().take(12).collect();
            let end: String = path.chars().skip(len - 31).collect();
            format!("{start}…{end}")
        } else {
            path.clone()
        }
    } else {
        format!("{label} ({})", index - first + 1)
    }
}
