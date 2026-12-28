use super::{Cmd, Panel, Studio};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window,
    base::TestTextExt,
    component::{ActiveTheme, IconName as Icon, button::ButtonVariants, input::Input},
    div, px,
};
use launchy_core::Direction;

impl Studio {
    pub(super) fn render_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut content = div().flex().flex_col().gap_4();
        let (title, accept) = match self.panel.as_ref().unwrap() {
            Panel::Step(editor) => {
                let title = if editor.id.is_some() {
                    "Edit step"
                } else {
                    "Add step"
                };
                content = content.child(self.render_editor(window, cx));
                (title.to_string(), "Save")
            }
            Panel::Name(cmd, field) => {
                content = content
                    .child("Profile name".test_text("Profile name"))
                    .child(
                        Input::new(field)
                            .id("profile-name")
                            .aria_label("Profile name"),
                    );
                let title = match cmd {
                    Cmd::Copy => "Copy profile",
                    Cmd::Rename => "Rename profile",
                    _ => "New profile",
                };
                (title.into(), "Save")
            }
            Panel::Delete => {
                content =
                    content.child("Both step lists will be removed. Running apps will stay open.");
                (
                    format!("Delete “{}”?", self.current().unwrap().name),
                    "Delete",
                )
            }
            Panel::Restore(_) => {
                content = content
                    .child("This will replace the edited Shutdown step with an automatic close.");
                ("Restore automatic close?".into(), "Restore")
            }
            Panel::Leave(_) => {
                content = content.child("Save this draft before leaving, or discard the changes.");
                ("Unsaved changes".into(), "Save")
            }
        };
        let t = cx.theme();
        let mut footer = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_end()
            .gap_2()
            .border_t_1()
            .border_color(t.border)
            .pt_3()
            .child(
                self.button("cancel", "Cancel", Cmd::Cancel, cx)
                    .min_w(px(80.))
                    .h(px(40.)),
            );
        if matches!(self.panel, Some(Panel::Leave(_))) {
            footer = footer.child(
                self.button("discard", "Discard", Cmd::Discard, cx)
                    .min_w(px(80.))
                    .h(px(40.)),
            );
        }
        let button = self
            .button("confirm", accept, Cmd::Confirm, cx)
            .min_w(px(88.))
            .h(px(40.))
            .font_weight(FontWeight::SEMIBOLD);
        let button = if matches!(self.panel, Some(Panel::Delete)) {
            button.danger()
        } else {
            button.primary()
        };
        let section = match self.panel {
            Some(Panel::Step(_)) if self.direction == Direction::Launch => "LAUNCH STEPS",
            Some(Panel::Step(_) | Panel::Restore(_)) => "SHUTDOWN STEPS",
            _ => "PROFILE",
        };
        div()
            .size_full()
            .flex()
            .justify_end()
            .bg(t.background.blend(t.foreground.opacity(0.04)))
            .child(
                div()
                    .w(px(540.))
                    .max_w_full()
                    .h_full()
                    .p_5()
                    .gap_3()
                    .flex()
                    .flex_col()
                    .bg(t.popover)
                    .border_l_1()
                    .border_color(t.border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .gap_1()
                            .pb_3()
                            .border_b_1()
                            .border_color(t.border)
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.muted_foreground)
                                    .child(section),
                            )
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            ),
                    )
                    .child(
                        div()
                            .id("panel-content")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p_1()
                            .child(content),
                    )
                    .children(self.error.clone().map(|message| {
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded(t.radius)
                            .bg(t.popover.blend(t.danger.opacity(0.08)))
                            .px_3()
                            .py_2()
                            .text_color(t.danger)
                            .child(Icon::CircleAlert)
                            .child(div().min_w_0().child(message))
                    }))
                    .child(footer.child(button)),
            )
            .into_any_element()
    }
}
