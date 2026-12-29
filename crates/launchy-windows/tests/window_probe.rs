#[cfg(windows)]
#[path = "helper/mod.rs"]
mod helper;

#[cfg(windows)]
fn main() {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    if helper::run_if_helper() {
        return;
    }

    let fixture = helper::Fixture::new(helper::Mode::Normal).expect("create helper fixture");
    let mut child = fixture.spawn().expect("start helper");
    let pid = child.0.id();
    let deadline = Instant::now() + Duration::from_secs(15);
    helper::wait_for_file(&fixture.ready(pid), deadline).expect("helper ready");
    loop {
        assert!(
            child.0.try_wait().expect("check helper").is_none(),
            "helper exited before WM_CLOSE"
        );
        if helper::post_close(pid).expect("enumerate and close helper") {
            break;
        }
        assert!(Instant::now() < deadline, "helper window not found");
        thread::sleep(Duration::from_millis(20));
    }
    loop {
        if let Some(status) = child.0.try_wait().expect("check helper exit") {
            assert!(status.success(), "helper failed: {status}");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "helper did not exit after WM_CLOSE"
        );
        thread::sleep(Duration::from_millis(20));
    }
    assert!(fixture.exited(pid).is_file(), "missing helper exit signal");
    println!("P2 window probe passed");
}

#[cfg(not(windows))]
fn main() {}
