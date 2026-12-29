use super::{Cmd, Panel, Studio, Theme};
use gpui_kit::{
    AnyElement, Context, Div, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    Window,
    base::TestTextExt,
    component::{
        ActiveTheme, Disableable, Icon as Glyph, IconName as Icon, Selectable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
    },
    div,
    prelude::FluentBuilder,
    px, rgb,
};
use launchy_core::{
    Action,
    Direction::{Launch, Shutdown},
    OnError, Origin, Outcome, Profile, Step, Wait,
};

fn row() -> Div {
    div().flex().items_center().gap_2()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn status(id: impl Into<SharedString>, text: &str) -> impl IntoElement {
    let text = SharedString::from(text.to_owned());
    let id: SharedString = id.into();
    div()
        .id(id)
        .role(Role::Status)
        .test_support()
        .aria_label(text.clone())
        .child(text.clone().test_text(text))
}
fn short(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.into();
    }
    let half = max / 2;
    format!(
        "{}…{}",
        text.chars().take(half).collect::<String>(),
        text.chars().skip(count - half).collect::<String>()
    )
}
fn app(path: &str) -> &str {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}
fn step_icon(action: &Action) -> Glyph {
    match action {
        Action::StartApp { .. } => Glyph::new(Icon::WindowRestore),
        Action::CloseApp { .. } => Glyph::new(Icon::CircleX),
        Action::SetRecording { .. } => Glyph::new(Icon::Mic),
        // These two pictograms aren't in Kit's default desktop asset bundle.
        Action::SetPlayback { .. } => Glyph::default().data(
            br#"
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
                 stroke="currentColor" stroke-width="2" stroke-linecap="round">
                <path d="M3 17v-5a9 9 0 0 1 18 0v5"/>
                <rect x="3" y="13" width="5" height="8" rx="2"/>
                <rect x="16" y="13" width="5" height="8" rx="2"/>
            </svg>"#,
        ),
        Action::Delay { .. } => Glyph::default().data(
            br#"
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
                 stroke="currentColor" stroke-width="2" stroke-linecap="round">
                <circle cx="12" cy="12" r="9"/>
                <path d="M12 7v5l3 2"/>
            </svg>"#,
        ),
    }
}

fn description(action: &Action) -> (String, String) {
    fn device(label: &str, volume: Option<u8>) -> String {
        match volume {
            Some(value) => format!("{label} · {value}%"),
            None => label.into(),
        }
    }
    match action {
        Action::StartApp { path, wait, .. } => {
            let detail = match wait {
                Wait::None => short(path, 40),
                Wait::Delay(ms) => format!("Wait {} s", *ms as f64 / 1000.),
                Wait::Window(ms) => format!("Wait for window · {} s timeout", *ms as f64 / 1000.),
            };
            (format!("Open {}", app(path)), detail)
        }
        Action::CloseApp { path } => (format!("Close {}", app(path)), short(path, 40)),
        Action::SetPlayback {
            label,
            volume_percent,
            ..
        } => ("Set playback device".into(), device(label, *volume_percent)),
        Action::SetRecording {
            label,
            volume_percent,
            ..
        } => (
            "Set recording device".into(),
            device(label, *volume_percent),
        ),
        Action::Delay { ms } => ("Wait".into(), format!("{} seconds", *ms as f64 / 1000.)),
    }
}
pub(super) fn progress(action: &Action) -> String {
    match action {
        Action::StartApp {
            path,
            wait: Wait::Window(_),
            ..
        } => format!("Waiting for {}", app(path)),
        Action::Delay { .. } => description(action).1,
        _ => description(action).0,
    }
}

impl Studio {
    fn button_focus(&self, id: SharedString, cx: &Context<Self>) -> FocusHandle {
        self.buttons
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    pub(super) fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        cmd: Cmd,
        cx: &Context<Self>,
    ) -> Button {
        let id: SharedString = id.into();
        let focus = self.button_focus(id.clone(), cx);
        Button::new(id)
            .ghost()
            .label(label)
            .track_focus(&focus)
            .disabled(self.busy || self.loading)
            .on_click(
                cx.listener(move |this, event: &gpui_kit::ClickEvent, w, cx| {
                    if matches!(cmd, Cmd::Run(_)) && event.click_count() > 1 {
                        return;
                    }
                    let narrow_library = w.viewport_size().width < px(1010.) && this.profiles_open;
                    let opening_panel = this.panel.is_none();
                    // Kit leaves focus where it was on mouse clicks. Give the controller
                    // the actual opener, or its persistent counterpart if it will disappear.
                    let opener = match cmd {
                        Cmd::Restore(id) => this.button_focus(format!("menu-{id}").into(), cx),
                        Cmd::New if narrow_library && !this.dirty() => {
                            this.button_focus("profiles".into(), cx)
                        }
                        _ => focus.clone(),
                    };
                    w.focus(&opener, cx);
                    this.dispatch(cmd, w, cx);
                    if opening_panel && this.focus_confirmation(w, cx) {
                        return;
                    }
                    if this.panel.is_none() && w.viewport_size().width < px(1010.) {
                        if matches!(cmd, Cmd::Profiles) && this.profiles_open {
                            w.focus(&this.button_focus("back".into(), cx), cx);
                        } else if narrow_library && !this.profiles_open {
                            w.focus(&this.button_focus("profiles".into(), cx), cx);
                        }
                    }
                }),
            )
    }

    fn focus_confirmation(&self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let confirmation = matches!(
            self.panel,
            Some(Panel::Delete | Panel::Restore(_) | Panel::Leave(_))
        );
        if confirmation {
            w.focus(&self.button_focus("cancel".into(), cx), cx);
        }
        confirmation
    }

    fn library(&self, cx: &Context<Self>) -> Div {
        let t = cx.theme();
        let dark = self.draft.settings.theme == Theme::Dark;
        col()
            .w(px(248.))
            .flex_shrink_0()
            .h_full()
            .p_4()
            .gap_4()
            .bg(t.popover)
            .border_r_1()
            .border_color(t.border)
            .child(
                row()
                    .h(px(52.))
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        Glyph::new(Icon::ChevronUp)
                            .with_size(px(22.))
                            .text_color(t.primary),
                    )
                    .child("Launchy"),
            )
            .child(
                self.button("new-profile", "New profile", Cmd::New, cx)
                    .icon(Icon::Plus)
                    .h(px(36.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted_foreground)
                    .child("PROFILES"),
            )
            .child(
                col()
                    .id("library")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_1()
                    .children(self.draft.profiles.iter().map(|p| {
                        let selected = self.selected == Some(p.id);
                        self.button(
                            format!("profile-{}", p.id),
                            short(&p.name, 18),
                            Cmd::Select(p.id),
                            cx,
                        )
                        .selected(selected)
                        .accessibility_label(p.name.clone())
                        .icon(Icon::GalleryVerticalEnd)
                        .when(selected, |button| {
                            button
                                .bg(t.popover.blend(t.primary.opacity(0.16)))
                                .text_color(t.primary)
                                .font_weight(FontWeight::SEMIBOLD)
                                .border_l_2()
                                .border_color(t.primary)
                        })
                        .w_full()
                        .h(px(44.))
                        .tooltip(p.name.clone())
                    })),
            )
            .child(
                div().border_t_1().border_color(t.border).pt_3().child(
                    self.button(
                        "theme",
                        if dark { "Dark theme" } else { "Light theme" },
                        Cmd::Theme,
                        cx,
                    )
                    .w_full()
                    .icon(if dark { Icon::Moon } else { Icon::Sun }),
                ),
            )
    }
    fn header(&self, p: &Profile, narrow: bool, cx: &Context<Self>) -> Div {
        let t = cx.theme();
        let blocked = self.dirty() || self.busy || self.loading;
        let actions = row()
            .items_start()
            .gap_3()
            .children([Launch, Shutdown].map(|dir| {
                let count = self.skips.get(&(p.id, dir)).map_or(0, |set| set.len());
                let btn = if dir == Launch {
                    self.button("launch", "Launch", Cmd::Run(dir), cx)
                        .primary()
                        .icon(Icon::Play)
                } else {
                    self.button("shutdown", "Shutdown", Cmd::Run(dir), cx)
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .color(t.background.blend(t.muted_foreground.opacity(0.82)))
                                .hover(t.popover.blend(t.muted_foreground.opacity(0.12)))
                                .active(t.popover.blend(t.muted_foreground.opacity(0.2))),
                        )
                        .border_1()
                        .when(!blocked, |button| button.bg(t.popover))
                        .icon(Icon::Square)
                        .tooltip("Run this profile’s shutdown steps")
                };
                col()
                    .items_center()
                    .gap_1()
                    .child(
                        btn.h(px(44.))
                            .w(px(if dir == Launch { 148. } else { 160. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .disabled(blocked),
                    )
                    .when(count > 0, |c| {
                        c.child(
                            div()
                                .text_size(px(13.))
                                .text_color(t.muted_foreground)
                                .child(format!("Skipping {count}")),
                        )
                    })
            }));
        let policy = if p.on_error == OnError::Stop {
            "Stop on error"
        } else {
            "Continue on error"
        };
        let title = col()
            .when(narrow, |c| c.w_full())
            .when(!narrow, |c| c.flex_1())
            .max_w_full()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(p.name.clone()),
            )
            .child(
                row()
                    .gap_1()
                    .child(
                        self.button("policy", policy, Cmd::Policy, cx)
                            .compact()
                            .dropdown_caret(true)
                            .text_color(t.muted_foreground)
                            .tooltip("Switch error policy"),
                    )
                    .child(self.button("rename", "Rename", Cmd::Rename, cx).compact())
                    .child(self.button("copy", "Copy", Cmd::Copy, cx).compact())
                    .child(self.button("delete", "Delete", Cmd::Delete, cx).compact()),
            );
        row()
            .justify_between()
            .gap_3()
            .pt_3()
            .pb_4()
            .border_b_1()
            .border_color(cx.theme().border)
            .when(narrow, |r| r.flex_col().items_start())
            .child(title)
            .child(actions)
    }
    fn step(&self, p: &Profile, i: usize, s: &Step, cx: &Context<Self>) -> Div {
        let t = cx.theme();
        let dir = self.direction;
        let id = s.id;
        let skip = self
            .skips
            .get(&(p.id, dir))
            .is_some_and(|set| set.contains(&id));
        let (title, mut detail) = description(&s.action);
        if dir == Shutdown {
            let origin = match s.origin {
                Origin::Manual => "Manual",
                Origin::Auto(_) => "Automatic",
                Origin::Edited(_) => "Edited",
            };
            detail = format!("{origin} · {detail}");
        }
        let current = self.active == Some(id);
        let outcome = self.outcomes.get(&id);
        let state = if skip {
            "Skipping once"
        } else if current {
            "Running"
        } else {
            match outcome {
                None => "",
                Some(Outcome::AlreadySatisfied) => "Already satisfied",
                Some(Outcome::Done) => "Done",
                Some(Outcome::NotRun) => "Not run",
                Some(Outcome::Skipped) => "Skipped",
                Some(Outcome::Failed(_)) => "Failed",
            }
        };
        let failed = matches!(outcome, Some(Outcome::Failed(_)));
        let state_color = if failed {
            t.danger
        } else if skip {
            rgb(if t.mode.is_dark() { 0xedc279 } else { 0x77511b }).into()
        } else if current {
            t.primary
        } else {
            t.muted_foreground
        };
        let menu_open = self.menu == Some(id);
        let restore =
            p.suppressed.contains(&id) || p.shutdown.iter().any(|s| s.origin == Origin::Edited(id));
        let menu = || {
            row()
                .flex_wrap()
                .justify_end()
                .px_2()
                .pb_2()
                .child(
                    self.button(
                        format!("up-{id}"),
                        "Move up",
                        Cmd::Move(id, i.saturating_sub(1)),
                        cx,
                    )
                    .icon(Icon::ArrowUp)
                    .disabled(self.busy || self.loading || i == 0),
                )
                .child(
                    self.button(format!("down-{id}"), "Move down", Cmd::Move(id, i + 1), cx)
                        .icon(Icon::ArrowDown)
                        .disabled(self.busy || self.loading || i + 1 == p.steps(dir).len()),
                )
                .when(restore, |r| {
                    r.child(self.button(
                        format!("restore-{id}"),
                        "Restore automatic close",
                        Cmd::Restore(id),
                        cx,
                    ))
                })
                .child(self.button(format!("remove-{id}"), "Remove", Cmd::Remove(id), cx))
        };
        col()
            .flex_shrink_0()
            .border_b_1()
            .border_color(t.border)
            .when(current, |c| {
                c.bg(t.background.blend(t.primary.opacity(0.08)))
            })
            .child(
                row()
                    .relative()
                    .h(px(72.))
                    .gap_4()
                    .px_2()
                    .when(current, |r| {
                        r.child(
                            div()
                                .absolute()
                                .left(px(0.))
                                .top(px(16.))
                                .bottom(px(16.))
                                .w(px(3.))
                                .rounded_full()
                                .bg(t.primary),
                        )
                    })
                    .child(
                        div()
                            .w(px(28.))
                            .flex_shrink_0()
                            .text_size(px(13.))
                            .text_color(t.muted_foreground)
                            .child(format!("{:02}", i + 1)),
                    )
                    .child(
                        div().flex_shrink_0().child(
                            step_icon(&s.action)
                                .with_size(px(20.))
                                .text_color(t.muted_foreground),
                        ),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if skip {
                                        t.muted_foreground
                                    } else {
                                        t.foreground
                                    })
                                    .truncate()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(t.muted_foreground)
                                    .truncate()
                                    .child(detail),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(13.))
                            .text_color(state_color)
                            .child(status(format!("state-{id}"), state)),
                    )
                    .child(
                        row()
                            .gap_1()
                            .child(
                                self.button(
                                    format!("skip-{id}"),
                                    if skip { "Include" } else { "Skip once" },
                                    Cmd::Skip(id),
                                    cx,
                                )
                                .w(px(92.))
                                .selected(skip)
                                .when(skip, |button| {
                                    button
                                        .bg(t.background.blend(t.muted_foreground.opacity(0.12)))
                                        .font_weight(FontWeight::SEMIBOLD)
                                }),
                            )
                            .child(
                                self.button(format!("edit-{id}"), "Edit", Cmd::Edit(Some(id)), cx)
                                    .icon(Icon::Settings2),
                            )
                            .child(
                                self.button(format!("menu-{id}"), "More", Cmd::Menu(id), cx)
                                    .icon(Icon::Ellipsis)
                                    .aria_expanded(menu_open)
                                    .selected(menu_open)
                                    .compact()
                                    .when(menu_open, |button| {
                                        button
                                            .bg(t.background.blend(t.muted_foreground.opacity(0.2)))
                                    }),
                            ),
                    ),
            )
            .when(menu_open, |c| c.child(menu()))
            .when_some(outcome, |c, o| {
                if let Outcome::Failed(e) = o {
                    c.child(div().pb_2().text_color(t.danger).child(e.message.clone()))
                } else {
                    c
                }
            })
    }
    fn workspace(&self, p: &Profile, narrow: bool, cx: &Context<Self>) -> Div {
        let t = cx.theme();
        let failed = self
            .outcomes
            .values()
            .any(|o| matches!(o, Outcome::Failed(_)));
        let tabs = row()
            .gap_1()
            .p_1()
            .rounded(px(8.))
            .bg(t.popover)
            .border_1()
            .border_color(t.border)
            .children([Launch, Shutdown].map(|dir| {
                let (id, label) = if dir == Launch {
                    ("tab-launch", "Launch")
                } else {
                    ("tab-shutdown", "Shutdown")
                };
                let selected = self.direction == dir;
                self.button(
                    id,
                    format!("{label}   {}", p.steps(dir).len()),
                    Cmd::Tab(dir),
                    cx,
                )
                .selected(selected)
                .aria_selected(selected)
                .rounded(px(5.))
                .when(selected, |button| {
                    button
                        .bg(t.popover.blend(t.muted_foreground.opacity(0.24)))
                        .text_color(t.foreground)
                        .font_weight(FontWeight::SEMIBOLD)
                        .border_b_2()
                        .border_color(t.primary)
                })
            }));
        col()
            .flex_1()
            .min_w_0()
            .h_full()
            .px_6()
            .pt_3()
            .when(!narrow, |c| c.px_8().pt_6())
            .gap_2()
            .when(narrow, |c| {
                c.child(
                    row().child(
                        self.button("profiles", "Profiles", Cmd::Profiles, cx)
                            .icon(Icon::Menu),
                    ),
                )
            })
            .child(self.header(p, narrow, cx))
            .child(
                row()
                    .gap_4()
                    .py_2()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Steps"),
                    )
                    .child(tabs)
                    .child(div().flex_1())
                    .child(
                        self.button("add-step", "Add step", Cmd::Edit(None), cx)
                            .icon(Icon::Plus)
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
            .child(
                col()
                    .id("steps")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(
                        p.steps(self.direction)
                            .iter()
                            .enumerate()
                            .map(|(i, s)| self.step(p, i, s, cx)),
                    )
                    .when(p.steps(self.direction).is_empty(), |c| {
                        c.child(
                            div()
                                .p_6()
                                .text_color(t.muted_foreground)
                                .child("No steps yet. Choose Add step to get started."),
                        )
                    }),
            )
            .child(
                row()
                    .border_t_1()
                    .border_color(t.border)
                    .h(px(56.))
                    .flex_shrink_0()
                    .when(self.busy || failed || !self.outcomes.is_empty(), |r| {
                        let (icon, color) = if self.busy {
                            (Icon::LoaderCircle, t.primary)
                        } else if failed {
                            (Icon::CircleAlert, t.danger)
                        } else {
                            (Icon::CircleCheck, t.primary)
                        };
                        r.child(Glyph::new(icon).with_size(px(18.)).text_color(color))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(13.))
                            .text_color(if self.busy {
                                t.primary
                            } else {
                                t.muted_foreground
                            })
                            .truncate()
                            .child(status("run-status", &self.status)),
                    ),
            )
    }
    fn content(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        let narrow = w.viewport_size().width < px(1010.);
        let t = cx.theme();
        let mut root = col().size_full();
        if self.loading {
            root = root.child(div().p_3().child("Working…"));
        }
        let conflict = self
            .conflict
            .then(|| launchy_store::Error::Conflict.to_string());
        if let Some(error) = self.error.as_ref().or(conflict.as_ref()) {
            root = root.child(
                row()
                    .px_4()
                    .py_2()
                    .child(
                        div()
                            .flex_1()
                            .text_color(t.danger)
                            .child(status("error", error)),
                    )
                    .when(self.unavailable || self.conflict, |r| {
                        r.child(self.button(
                            "retry",
                            if self.conflict { "Reload" } else { "Retry" },
                            Cmd::Retry,
                            cx,
                        ))
                    }),
            );
        }
        if self.unavailable {
            return root.into_any_element();
        }
        if self.dirty() {
            root = root.child(
                row()
                    .p_2()
                    .bg(t.popover)
                    .child(
                        div()
                            .flex_1()
                            .child("Save or discard changes before running."),
                    )
                    .child(self.button("discard", "Discard", Cmd::Discard, cx))
                    .child(self.button("save", "Save", Cmd::Save, cx).outline()),
            );
        }
        let body = if let Some(p) = self.current() {
            row()
                .flex_1()
                .min_h_0()
                .when(!narrow || self.profiles_open, |r| r.child(self.library(cx)))
                .when(!narrow || !self.profiles_open, |r| {
                    r.child(self.workspace(p, narrow, cx))
                })
                .when(narrow && self.profiles_open, |r| {
                    r.child(self.button("back", "Back to steps", Cmd::Profiles, cx))
                })
        } else {
            col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_4()
                .child(
                    div()
                        .text_2xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Create your first profile".test_text("Create your first profile")),
                )
                .child(
                    self.button("new-profile", "New profile", Cmd::New, cx)
                        .primary()
                        .icon(Icon::Plus)
                        .h(px(44.)),
                )
                .child(self.button("theme", "Switch theme", Cmd::Theme, cx))
        };
        root.child(body).into_any_element()
    }
}

impl Render for Studio {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if self.panel.is_some() {
            self.render_panel(w, cx)
        } else {
            self.content(w, cx)
        };
        div()
            .size_full()
            .track_focus(&self.focus)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .font_family(cx.theme().font_family.clone())
            .text_size(px(15.))
            .capture_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, w, cx| {
                let key = &event.keystroke;
                if key.key == "w" && key.modifiers.control {
                    this.dispatch(Cmd::Close, w, cx);
                    this.focus_confirmation(w, cx);
                    cx.stop_propagation();
                }
                if key.key == "escape" {
                    this.dispatch(Cmd::Cancel, w, cx);
                    cx.stop_propagation();
                }
                if key.key == "s" && key.modifiers.control {
                    this.dispatch(Cmd::Save, w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(content)
    }
}
