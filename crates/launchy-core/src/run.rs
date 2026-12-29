use crate::*;
use std::{collections::HashSet, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    AlreadySatisfied,
    Skipped,
    Failed(Failure),
    NotRun,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub run_id: Uuid,
    pub steps: Vec<(Uuid, Outcome)>,
}

impl Report {
    pub fn errors(&self) -> usize {
        self.steps
            .iter()
            .filter(|(_, status)| matches!(status, Outcome::Failed(_)))
            .count()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    RunStarted {
        run_id: Uuid,
        profile: Uuid,
        direction: Direction,
    },
    StepStarted {
        run_id: Uuid,
        step: Uuid,
    },
    StepFinished {
        run_id: Uuid,
        step: Uuid,
        outcome: Outcome,
    },
    RunFinished {
        run_id: Uuid,
        errors: usize,
    },
}

pub fn run(
    snapshot: &Profile,
    direction: Direction,
    skip_ids: &HashSet<Uuid>,
    ports: &mut Ports<'_>,
    events: &mut dyn FnMut(Event),
) -> Result<Report, Invalid> {
    snapshot.validate()?;
    let steps = snapshot.steps(direction);
    if skip_ids
        .iter()
        .any(|skip| !steps.iter().any(|s| s.id == *skip))
    {
        return Err(Invalid("Unknown step for this profile and direction."));
    }
    let run_id = Uuid::new_v4();
    let mut report = Report {
        run_id,
        steps: Vec::with_capacity(steps.len()),
    };
    events(Event::RunStarted {
        run_id,
        profile: snapshot.id,
        direction,
    });
    let mut stopped = false;
    for Step { id, action, .. } in steps {
        let step = *id;
        let outcome = if stopped {
            Outcome::NotRun
        } else {
            events(Event::StepStarted { run_id, step });
            if skip_ids.contains(id) {
                Outcome::Skipped
            } else {
                match execute(action, ports) {
                    Ok(Change::Done) => Outcome::Done,
                    Ok(Change::AlreadySatisfied) => Outcome::AlreadySatisfied,
                    Err(e) => {
                        stopped = snapshot.on_error == OnError::Stop;
                        Outcome::Failed(e)
                    }
                }
            }
        };
        events(Event::StepFinished {
            run_id,
            step,
            outcome: outcome.clone(),
        });
        report.steps.push((step, outcome));
    }
    events(Event::RunFinished {
        run_id,
        errors: report.errors(),
    });
    Ok(report)
}

fn execute(action: &Action, ports: &mut Ports<'_>) -> Result<Change, Failure> {
    let duration = |ms: u32| Duration::from_millis(ms.into());
    match action {
        Action::StartApp {
            path,
            if_running,
            wait,
        } => {
            let change = ports
                .processes
                .start(path, *if_running == IfRunning::StartAnother)?;
            match wait {
                Wait::None => {}
                Wait::Delay(ms) => ports.clock.sleep(duration(*ms)),
                Wait::Window(ms) => {
                    let end = ports.clock.now().saturating_add(duration(*ms));
                    loop {
                        if ports.clock.now() <= end
                            && ports.processes.window_ready()?
                            && ports.clock.now() <= end
                        {
                            break;
                        }
                        let remaining = end.saturating_sub(ports.clock.now());
                        if remaining.is_zero() {
                            return Err(Failure::new(
                                Code::Timeout,
                                "The window did not appear. Increase the timeout or use a delay.",
                            ));
                        }
                        ports.clock.sleep(remaining.min(duration(50)));
                    }
                }
            }
            Ok(change)
        }
        Action::CloseApp { path } => ports.processes.close(path, Duration::from_secs(10)),
        Action::Delay { ms } => {
            ports.clock.sleep(duration(*ms));
            Ok(Change::Done)
        }
        Action::SetPlayback {
            endpoint_id,
            volume_percent,
            ..
        } => ports
            .audio
            .set(Flow::Playback, endpoint_id, *volume_percent),
        Action::SetRecording {
            endpoint_id,
            volume_percent,
            ..
        } => ports
            .audio
            .set(Flow::Recording, endpoint_id, *volume_percent),
    }
}
