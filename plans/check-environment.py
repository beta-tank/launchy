"""Smoke test for the Launchy development image. No package installation."""
import os
from pathlib import Path
import subprocess
import tempfile


MANIFEST = """
[package]
name = "launchy-kit-probe"
version = "0.0.0"
edition = "2024"
publish = false

[dev-dependencies]
gpui-kit = { version = "=1.1.0", features = ["test-support"] }

[profile.dev]
debug = 0
"""

SMOKE = """
#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn smoke(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
    }
}
"""

RENDER = """
use gpui_kit::{
    AppContext, HeadlessAppContext, platform, assets, WindowOptions, WindowBounds,
    Bounds, Context, Render, Window, IntoElement, div, rgb, px, size, prelude::*,
    test::TestWindowExt,
};

struct Studio;
impl Render for Studio {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0x13242a)).text_color(rgb(0xfafafa)).child("Launch")
    }
}

#[test]
fn studio_render() {
    let mut cx = HeadlessAppContext::with_platform(
        platform::current_platform(true).text_system(),
        std::sync::Arc::new(assets::Assets),
        platform::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    let opts = WindowOptions {
        show: false,
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(), size: size(px(160.), px(90.)),
        })),
        ..Default::default()
    };
    let opening = cx.update(|cx| gpui_kit::open_window(opts, cx, |_, cx| cx.new(|_| Studio)));
    cx.run_until_parked();
    let mut opening = std::pin::pin!(opening);
    let std::task::Poll::Ready(Ok((handle, _))) =
        opening.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
        else { panic!("offscreen window did not open") };
    cx.update_window(handle, |_, w, cx| w.render_frame(cx)).unwrap();
    let frame = cx.capture_screenshot(handle).unwrap();
    assert!(frame.pixels().any(|p| p != frame.get_pixel(0, 89)), "blank frame");
}
"""


def main():
    base = Path("/tmp/opencode")
    with tempfile.TemporaryDirectory(dir=base if base.is_dir() else None) as temp:
        work = Path(temp)
        env = dict(os.environ, XDG_RUNTIME_DIR=temp, RUSTUP_TOOLCHAIN="1.101.0")
        for key in ("DISPLAY", "WAYLAND_DISPLAY"):
            env.pop(key, None)
        env["RUSTUP_AUTO_INSTALL"] = "0"

        def run(*cmd):
            print("+", *cmd, flush=True)
            subprocess.run(cmd, check=True, cwd=work, env=env)

        run("rustc", "-V")
        run("cargo", "fmt", "--version")
        run("cargo", "clippy", "--version")
        run("pkg-config", "--cflags", "--libs", "fontconfig", "xkbcommon-x11", "x11-xcb")
        (work / "src").mkdir()
        (work / "tests").mkdir()
        (work / "Cargo.toml").write_text(MANIFEST)
        (work / "src/lib.rs").write_text(SMOKE)
        (work / "tests/render.rs").write_text(RENDER)
        run("cargo", "generate-lockfile", "--quiet")
        run("cargo", "check", "--locked", "--lib", "--target", "x86_64-pc-windows-msvc")
        run("cargo", "test", "--locked", "--jobs", "4", "--quiet")
        print("PASS: toolchain, Windows metadata, GPUI initialization and Linux offscreen frame")


if __name__ == "__main__":
    main()
