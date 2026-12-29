#![cfg(target_os = "linux")]

use gpui_kit::{
    AnyWindowHandle, Bounds, HeadlessAppContext, Rgba, WindowBounds,
    assets::Assets,
    component::ActiveTheme,
    platform::{current_headless_renderer, current_platform},
    point, px, size,
    test::TestWindowExt,
};
use launchy_core::{Change, Failure, Processes, Profile};
use launchy_store::{Config, Store, Theme};
use launchy_ui::{
    backend::{Devices, Platform},
    init_studio, open_studio_with, studio_window_options,
};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[path = "../../launchy-core/tests/support/mod.rs"]
mod fixture;
mod support;

struct Stage(Arc<Mutex<mpsc::Receiver<()>>>, fixture::System);

impl Platform for Stage {
    fn devices(&self) -> Option<Devices> {
        Some(Devices {
            audio: Box::new(self.1.clone()),
            clock: Box::new(self.1.clone()),
            apps: Box::new(Stage(self.0.clone(), self.1.clone())),
        })
    }
}

impl Processes for Stage {
    fn running(&mut self) -> Result<Vec<String>, Failure> {
        fixture::System::default().running()
    }
    fn start(&mut self, _: &str, _: bool) -> Result<Change, Failure> {
        Ok(Change::Done)
    }
    fn window_ready(&mut self) -> Result<bool, Failure> {
        self.0
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(15))
            .unwrap();
        Ok(true)
    }
    fn close(&mut self, _: &str, _: Duration) -> Result<Change, Failure> {
        unreachable!()
    }
}

fn wait_for_status(cx: &mut HeadlessAppContext, handle: AnyWindowHandle, expected: &str) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        cx.run_until_parked();
        let text = cx
            .update_window(handle, |_, w, cx| {
                w.render_frame(cx);
                w.find("run-status").label().unwrap().to_owned()
            })
            .unwrap();
        if text == expected {
            break;
        }
        assert!(Instant::now() < deadline, "expected {expected}, saw {text}");
        std::thread::yield_now();
    }
}

#[test]
fn v1_studio_screens() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/frames");
    fs::create_dir_all(&directory).unwrap();
    let mut cx = HeadlessAppContext::with_platform(
        current_platform(true).text_system(),
        Arc::new(Assets),
        current_headless_renderer,
    );
    cx.allow_parking();
    cx.update(init_studio);
    for theme in [Theme::Dark, Theme::Light] {
        for (width, height, scale) in [(1120, 740, 1.), (800, 560, 1.), (800, 560, 1.5)] {
            for empty in [true, false] {
                let root = tempfile::tempdir().unwrap();
                let store = Store::new(root.path());
                let (send, recv) = mpsc::channel();
                let mut os = fixture::System::default();
                os.missing_mic = true;
                let mut config = Config::default();
                config.settings.theme = theme;
                let mut profile = fixture::live();
                if width == 800 {
                    profile.rename("Live stream · Sound check and very long profile name for the music studio").unwrap();
                }
                let last = profile.launch.last().unwrap().id;
                if !empty {
                    config.profiles = vec![
                        profile,
                        Profile::new("Focus").unwrap(),
                        Profile::new("Podcast").unwrap(),
                    ];
                }
                store.save(&config).unwrap();
                let opening = cx.update(|cx| {
                    let mut options = studio_window_options(cx);
                    options.window_bounds = Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(width as f32), px(height as f32)),
                    }));
                    options.show = false;
                    options.focus = false;
                    open_studio_with(
                        options,
                        store,
                        Arc::new(Stage(Arc::new(Mutex::new(recv)), os.clone())),
                        cx,
                    )
                });
                cx.run_until_parked();
                let handle = support::ready(opening).unwrap();
                cx.simulate_window_scale_factor_change(handle, scale);
                let stem = format!("{theme:?}-{width}x{height}-{scale}");
                let capture = |cx: &mut HeadlessAppContext, state: &str| {
                    cx.run_until_parked();
                    cx.update_window(handle, |_, w, cx| w.render_frame(cx))
                        .unwrap();
                    let image = cx
                        .capture_screenshot(handle)
                        .expect("Linux requires real offscreen rendering");
                    assert_eq!(
                        image.dimensions(),
                        (
                            (width as f32 * scale) as u32,
                            (height as f32 * scale) as u32
                        )
                    );
                    image
                        .save(directory.join(format!("{stem}-{state}.png")))
                        .unwrap();
                    image
                };
                let click = |cx: &mut HeadlessAppContext, id: &str| {
                    cx.update_window(handle, |_, w, cx| {
                        w.click(gpui_kit::SharedString::from(id.to_owned()), cx)
                    })
                    .unwrap();
                    cx.run_until_parked();
                };
                let before = capture(&mut cx, if empty { "empty" } else { "steps" });
                let border_contrast =
                    |id: &'static str, cx: &mut HeadlessAppContext, pixels: &[u8]| {
                        cx.update_window(handle, |_, w, cx| {
                            let b = w.find(id).bounds();
                            let x = (f32::from(b.center().x) * scale) as usize;
                            let y = (f32::from(b.top()) * scale) as usize;
                            let stride = (width as f32 * scale) as usize;
                            let pixel = |y: usize| {
                                let i = 4 * (y * stride + x);
                                let channel = |i: usize| f32::from(pixels[i]) / 255.;
                                Rgba {
                                    r: channel(i),
                                    g: channel(i + 1),
                                    b: channel(i + 2),
                                    a: channel(i + 3),
                                }
                            };
                            let surface = if id == "shutdown" {
                                cx.theme().background
                            } else {
                                cx.theme().popover
                            };
                            let ratio = (y.saturating_sub(1)..=y + 2)
                                .map(|line| contrast(pixel(line), surface.into()))
                                .fold(0., f32::max);
                            assert!(ratio >= 3., "{stem}: {id} border contrast {ratio}");
                        })
                        .unwrap();
                    };
                let (primary, accent, canvas) = cx
                    .update_window(handle, |_, w, cx| {
                        let t = cx.theme();
                        for (fg, bg) in [
                            (t.foreground, t.background),
                            (t.muted_foreground, t.background),
                            (t.foreground, t.popover),
                            (t.muted_foreground, t.popover),
                            (t.primary_foreground, t.primary),
                            (t.primary_foreground, t.primary_hover),
                            (t.primary_foreground, t.primary_active),
                            (t.danger, t.background),
                            (t.primary, t.background),
                        ] {
                            assert!(contrast(fg.into(), bg.into()) >= 4.5);
                        }
                        assert!(contrast(t.ring.into(), t.popover.into()) >= 3.);
                        assert_eq!(w.scale_factor(), scale);
                        let bounds = |id: &'static str| {
                            let element = w.find(id);
                            assert!(element.visible(), "{id} in {stem}");
                            let bounds = element.bounds();
                            assert!(bounds.left() >= px(0.) && bounds.right() <= px(width as f32));
                            assert!(bounds.top() >= px(0.) && bounds.bottom() <= px(height as f32));
                            bounds
                        };
                        let primary = if empty {
                            bounds("new-profile")
                        } else {
                            let launch = bounds("launch");
                            assert!(launch.right() <= bounds("shutdown").left());
                            assert!(launch.bottom() <= bounds("tab-launch").top());
                            assert!(bounds("tab-launch").right() <= bounds("tab-shutdown").left());
                            assert!(bounds("tab-shutdown").right() <= bounds("add-step").left());
                            launch
                        };
                        assert!(primary.size.height >= px(40.));
                        (primary, Rgba::from(t.primary), Rgba::from(t.background))
                    })
                    .unwrap();
                for (x, y, color) in [
                    (
                        f32::from(primary.left()) + 6.,
                        f32::from(primary.center().y),
                        accent,
                    ),
                    (width as f32 - 4., height as f32 - 5., canvas),
                ] {
                    let pixel = before.get_pixel((x * scale) as u32, (y * scale) as u32);
                    for (channel, expected) in [color.r, color.g, color.b].into_iter().enumerate() {
                        assert!(
                            (f32::from(pixel[channel]) / 255. - expected).abs() <= 0.02,
                            "{stem} {pixel:?} {color:?}"
                        );
                    }
                    assert_eq!(pixel[3], 255);
                }
                if empty {
                    click(&mut cx, "new-profile");
                    let after = capture(&mut cx, "new");
                    assert!(before.as_raw() != after.as_raw());
                } else {
                    border_contrast("shutdown", &mut cx, before.as_raw());
                    if width == 1120 {
                        click(&mut cx, &format!("skip-{last}"));
                        capture(&mut cx, "skip");
                    }
                    click(&mut cx, "launch");
                    wait_for_status(&mut cx, handle, "Step 3 of 5 · Waiting for OBS Studio");
                    let waiting = capture(&mut cx, "waiting");
                    send.send(()).unwrap();
                    wait_for_status(&mut cx, handle, "Finished with 1 error");
                    assert_eq!(os.drain(), ["Playback hp", "Recording usb", "wait 2000"]);
                    let error = capture(&mut cx, "error");
                    cx.update_window(handle, |_, w, _| {
                        let failed = w.find(gpui_kit::SharedString::from(format!(
                            "state-{}",
                            config.profiles[0].launch[1].id
                        )));
                        assert!(
                            failed.visible() && failed.label() == Some("Failed"),
                            "show the failed step after completion"
                        );
                    })
                    .unwrap();
                    assert!(waiting.as_raw() != error.as_raw());
                    click(&mut cx, "add-step");
                    let editor = capture(&mut cx, "editor");
                    border_contrast("editor-start-app", &mut cx, editor.as_raw());
                    click(&mut cx, "editor-close-app");
                    let closing = capture(&mut cx, "close-app");
                    border_contrast("editor-close-app", &mut cx, closing.as_raw());
                    assert!(editor.as_raw() != closing.as_raw());
                    click(&mut cx, "editor-playback");
                    click(&mut cx, "editor-device-hp");
                    capture(&mut cx, "audio");
                    cx.update_window(handle, |_, w, _| {
                        let save = w.find("confirm");
                        let volume = w.find("editor-volume");
                        assert!(
                            volume.visible() && volume.bounds().bottom() <= save.bounds().top()
                        );
                        assert!(save.visible() && save.bounds().bottom() <= px(height as f32));
                        assert!(w.find("cancel").bounds().right() <= save.bounds().left());
                    })
                    .unwrap();
                }
                cx.update_window(handle, |_, w, _| w.remove_window())
                    .unwrap();
            }
        }
    }
}

fn contrast(foreground: Rgba, background: Rgba) -> f32 {
    fn luminance(color: Rgba) -> f32 {
        fn linear(channel: f32) -> f32 {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        }
        assert_eq!(color.a, 1.);
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }
    let foreground = luminance(foreground);
    let background = luminance(background);
    (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05)
}
