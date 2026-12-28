#![forbid(unsafe_code)]

pub mod backend;
mod controller;
use controller::Studio;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Result, Task, TitlebarOptions, WindowBounds, WindowOptions,
    component::{Theme, ThemeMode},
    px, rgb, size,
};
use launchy_store::Store;
use std::sync::Arc;

pub fn init_studio(cx: &mut App) {
    gpui_kit::init(cx);
    set_studio_theme(ThemeMode::Dark, cx);
}

pub fn set_studio_theme(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        let (canvas, surface, text, muted, accent, on_accent, hover, pressed, divider, error) =
            match mode {
                ThemeMode::Dark => (
                    0x11151c, 0x1b222d, 0xf0f5fa, 0xaab8c9, 0x55e2bd, 0x09251f, 0x77ebcc, 0x40caa6,
                    0x303b49, 0xff938f,
                ),
                ThemeMode::Light => (
                    0xf2f5f8, 0xffffff, 0x18212e, 0x506079, 0x006c59, 0xffffff, 0x005e4e, 0x004e41,
                    0xd6dfe8, 0xac2533,
                ),
            };
        theme.background = rgb(canvas).into();
        theme.popover = rgb(surface).into();
        theme.foreground = rgb(text).into();
        theme.muted_foreground = rgb(muted).into();
        theme.primary = rgb(accent).into();
        theme.primary_foreground = rgb(on_accent).into();
        theme.primary_hover = rgb(hover).into();
        theme.primary_active = rgb(pressed).into();
        theme.button_primary = theme.primary;
        theme.button_primary_foreground = theme.primary_foreground;
        theme.button_primary_hover = theme.primary_hover;
        theme.button_primary_active = theme.primary_active;
        theme.ring = theme.primary;
        theme.border = rgb(divider).into();
        theme.danger = rgb(error).into();
        theme.radius = px(8.);
    });
}

pub fn studio_window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("Launchy".into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::centered(None, size(px(1120.), px(740.)), cx)),
        window_min_size: Some(size(px(800.), px(560.))),
        ..Default::default()
    }
}

pub fn open_studio(options: WindowOptions, cx: &mut App) -> Task<Result<AnyWindowHandle>> {
    let opening = gpui_kit::open_window(options, cx, |w, cx| cx.new(|cx| Studio::native(w, cx)));
    cx.spawn(async move |_| opening.await.map(|(window, _)| window))
}

pub fn open_studio_with(
    options: WindowOptions,
    store: Store,
    platform: Arc<dyn backend::Platform>,
    cx: &mut App,
) -> Task<Result<AnyWindowHandle>> {
    let opening = gpui_kit::open_window(options, cx, move |w, cx| {
        cx.new(|cx| Studio::new(Ok(store), platform, w, cx))
    });
    cx.spawn(async move |_| opening.await.map(|(window, _)| window))
}
