#![cfg_attr(windows, windows_subsystem = "windows")]

use gpui_kit::{TaskExt, application, assets::Assets};
use launchy_ui::{init_studio, open_studio, studio_window_options};

fn main() {
    application().with_assets(Assets).run(|cx| {
        init_studio(cx);
        open_studio(studio_window_options(cx), cx).detach_and_log_err(cx);
    });
}
