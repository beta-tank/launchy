mod support;
use launchy_core::{Direction::*, *};
use support::{System, live};

fn execute(p: &Profile, dir: Direction, skip: &[Uuid], system: &System) -> Report {
    let mut events = Vec::new();
    let report = run(
        p,
        dir,
        &skip.iter().copied().collect(),
        &mut Ports {
            audio: &mut system.clone(),
            processes: &mut system.clone(),
            clock: &mut system.clone(),
        },
        &mut |event| events.push(event),
    )
    .unwrap();
    let run_id = report.run_id;
    let mut expected = vec![Event::RunStarted {
        run_id,
        profile: p.id,
        direction: dir,
    }];
    assert_eq!(report.steps.len(), p.steps(dir).len());
    for ((step, outcome), source) in report.steps.iter().zip(p.steps(dir)) {
        assert_eq!(source.id, *step);
        if *outcome != Outcome::NotRun {
            expected.push(Event::StepStarted {
                run_id,
                step: *step,
            });
        }
        expected.push(Event::StepFinished {
            run_id,
            step: *step,
            outcome: outcome.clone(),
        });
    }
    expected.push(Event::RunFinished {
        run_id,
        errors: report.errors(),
    });
    assert_eq!(events, expected);
    report
}

#[test]
fn c4_independent_directions_and_profiles() {
    let p = live();
    let shutdown = |chat_open| {
        let mut fresh = System::default();
        fresh.chat_open = chat_open;
        let report = execute(&p, Shutdown, &[], &fresh);
        assert_eq!(report.errors(), 0);
        assert_eq!(
            report.steps[1].1,
            if chat_open {
                Outcome::Done
            } else {
                Outcome::AlreadySatisfied
            }
        );
        assert_eq!(
            fresh.drain(),
            [
                r"close C:\Apps\OBS Studio.exe",
                r"close C:\Apps\Chat.exe",
                "Playback sp",
                "Recording desk"
            ]
        );
    };
    shutdown(false);
    let system = System::default();
    let report = execute(&p, Launch, &[p.launch[4].id], &system);
    assert_eq!(report.steps[4].1, Outcome::Skipped);
    assert_eq!(
        system.drain(),
        [
            "Playback hp",
            "Recording usb",
            r"open C:\Apps\OBS Studio.exe false",
            "window",
            "wait 2000"
        ]
    );
    shutdown(true);
    execute(&p.duplicate("Focus").unwrap(), Launch, &[], &system);
    let focus = system.drain();
    execute(&p, Launch, &[], &system);
    assert_eq!(system.drain(), focus);
    assert_eq!(focus.last().unwrap(), r"open C:\Apps\Chat.exe false");
    shutdown(false);
    let all = p.launch.iter().map(|s| s.id).collect::<Vec<_>>();
    assert_eq!(execute(&p, Launch, &all, &system).errors(), 0);
    execute(&Profile::new("Empty").unwrap(), Shutdown, &[], &system);
    assert!(system.drain().is_empty());
}

#[test]
fn c3_stop_continue_waits_and_invalid_input() {
    let mut p = live();
    let mut system = System::default();
    system.missing_mic = true;
    if let Action::StartApp {
        wait, if_running, ..
    } = &mut p.launch[2].action
    {
        *if_running = IfRunning::StartAnother;
        *wait = Wait::Delay(120);
    }
    let report = execute(&p, Launch, &[p.launch[3].id], &system);
    assert_eq!(report.errors(), 1);
    assert_eq!(
        system.drain(),
        [
            "Playback hp",
            "Recording usb",
            r"open C:\Apps\OBS Studio.exe true",
            "wait 120",
            r"open C:\Apps\Chat.exe false"
        ]
    );
    p.on_error = OnError::Stop;
    let report = execute(&p, Launch, &[p.launch[3].id], &system);
    assert_eq!(report.errors(), 1);
    assert!(report.steps[2..].iter().all(|s| s.1 == Outcome::NotRun));
    assert_eq!(system.drain(), ["Playback hp", "Recording usb"]);
    let skip = [p.shutdown[0].id].into_iter().collect();
    assert!(
        run(
            &p,
            Launch,
            &skip,
            &mut Ports {
                audio: &mut system.clone(),
                processes: &mut system.clone(),
                clock: &mut system.clone()
            },
            &mut |_| panic!()
        )
        .is_err()
    );
    assert!(system.drain().is_empty());
}
