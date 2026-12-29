use crate::{Action, Direction, Invalid, OnError, Origin, Profile, Step, Uuid, Wait};
use std::collections::{HashMap, HashSet};

impl Profile {
    pub fn new(name: impl AsRef<str>) -> Result<Self, Invalid> {
        let name = name.as_ref().trim();
        validate_name(name)?;
        Ok(Self {
            id: Uuid::new_v4(),
            name: name.into(),
            on_error: OnError::default(),
            launch: Vec::new(),
            shutdown: Vec::new(),
            suppressed: Default::default(),
        })
    }

    pub fn duplicate(&self, name: impl AsRef<str>) -> Result<Self, Invalid> {
        self.validate()?;
        let mut copy = self.clone();
        copy.id = Uuid::new_v4();
        copy.name = name.as_ref().trim().into();
        let mut launch_ids = HashMap::new();
        for step in &mut copy.launch {
            let new_id = Uuid::new_v4();
            launch_ids.insert(step.id, new_id);
            step.id = new_id;
        }
        for step in &mut copy.shutdown {
            step.id = Uuid::new_v4();
            step.origin = match step.origin {
                Origin::Auto(source) => Origin::Auto(launch_ids[&source]),
                Origin::Edited(source) => Origin::Edited(launch_ids[&source]),
                Origin::Manual => Origin::Manual,
            };
        }
        copy.suppressed = self.suppressed.iter().map(|id| launch_ids[id]).collect();
        copy.validate()?;
        Ok(copy)
    }

    pub fn rename(&mut self, name: impl AsRef<str>) -> Result<(), Invalid> {
        self.change(|draft| {
            draft.name = name.as_ref().trim().into();
            Ok(())
        })
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        validate_name(self.name.trim())?;
        let mut ids = HashSet::from([self.id]);
        if self.id.is_nil() {
            return Err(Invalid("The profile ID must not be nil."));
        }
        for step in self.launch.iter().chain(&self.shutdown) {
            if step.id.is_nil() || !ids.insert(step.id) {
                return Err(Invalid(
                    "Step IDs must be non-nil and unique in the profile.",
                ));
            }
            validate_action(&step.action)?;
        }

        let mut starts = HashMap::new();
        for step in &self.launch {
            if step.origin != Origin::Manual {
                return Err(Invalid("Launch steps must have manual origin."));
            }
            if let Action::StartApp { path, .. } = &step.action {
                starts.insert(step.id, path);
            }
        }
        for source in &self.suppressed {
            if starts.remove(source).is_none() {
                return Err(Invalid(
                    "Only a Launch StartApp can suppress an automatic close.",
                ));
            }
        }
        for step in &self.shutdown {
            match step.origin {
                Origin::Auto(source) => {
                    let path = starts
                        .remove(&source)
                        .ok_or(Invalid("Invalid or duplicate Shutdown link."))?;
                    if !matches!(&step.action, Action::CloseApp { path: close_path } if close_path == path)
                    {
                        return Err(Invalid("An automatic close must match its Launch path."));
                    }
                }
                Origin::Edited(source) => {
                    starts
                        .remove(&source)
                        .ok_or(Invalid("Invalid or duplicate Shutdown link."))?;
                }
                Origin::Manual => {}
            }
        }
        if !starts.is_empty() {
            return Err(Invalid(
                "A Launch StartApp needs a Shutdown link or suppression.",
            ));
        }
        Ok(())
    }

    pub fn add(&mut self, direction: Direction, action: Action) -> Result<Uuid, Invalid> {
        self.change(|draft| {
            let id = Uuid::new_v4();
            if let (Direction::Launch, Action::StartApp { path, .. }) = (direction, &action) {
                draft.shutdown.push(new_auto_close(id, path));
            }
            draft.steps_mut(direction).push(Step {
                id,
                action,
                origin: Origin::Manual,
            });
            Ok(id)
        })
    }

    pub fn edit(&mut self, direction: Direction, id: Uuid, action: Action) -> Result<(), Invalid> {
        self.change(|draft| {
            let index = draft.step_index(direction, id)?;
            match direction {
                Direction::Launch => {
                    match (&draft.launch[index].action, &action) {
                        (Action::StartApp { .. }, Action::StartApp { path, .. }) => {
                            if let Some(close) = draft
                                .shutdown
                                .iter_mut()
                                .find(|step| step.origin == Origin::Auto(id))
                            {
                                close.action = close_action(path);
                            }
                        }
                        (Action::StartApp { .. }, _) => draft.detach(id),
                        (_, Action::StartApp { path, .. }) => {
                            draft.shutdown.push(new_auto_close(id, path));
                        }
                        (_, _) => {}
                    }
                    draft.launch[index].action = action;
                }
                Direction::Shutdown => {
                    let step = &mut draft.shutdown[index];
                    if step.action == action {
                        return Ok(());
                    }
                    step.action = action;
                    if let Origin::Auto(source) = step.origin {
                        step.origin = Origin::Edited(source);
                    }
                }
            }
            Ok(())
        })
    }

    pub fn move_to(&mut self, direction: Direction, id: Uuid, index: usize) -> Result<(), Invalid> {
        self.change(|draft| {
            let from = draft.step_index(direction, id)?;
            let steps = draft.steps_mut(direction);
            if index >= steps.len() {
                return Err(Invalid("Step position is out of bounds."));
            }
            let step = steps.remove(from);
            steps.insert(index, step);
            Ok(())
        })
    }

    pub fn remove(&mut self, direction: Direction, id: Uuid) -> Result<(), Invalid> {
        self.change(|draft| {
            let index = draft.step_index(direction, id)?;
            let step = draft.steps_mut(direction).remove(index);
            match (direction, step.action, step.origin) {
                (Direction::Launch, Action::StartApp { .. }, _) => draft.detach(id),
                (Direction::Shutdown, _, Origin::Auto(source) | Origin::Edited(source)) => {
                    draft.suppressed.insert(source);
                }
                _ => {}
            }
            Ok(())
        })
    }

    pub fn restore(&mut self, source_id: Uuid, confirm: bool) -> Result<(), Invalid> {
        self.change(|draft| {
            let index = draft.step_index(Direction::Launch, source_id)?;
            let Action::StartApp { path, .. } = &draft.launch[index].action else {
                return Err(Invalid(
                    "Only a Launch StartApp can restore an automatic close.",
                ));
            };
            if draft.suppressed.remove(&source_id) {
                draft.shutdown.push(new_auto_close(source_id, path));
            } else if let Some(step) = draft
                .shutdown
                .iter_mut()
                .find(|step| step.origin == Origin::Edited(source_id))
            {
                if !confirm {
                    return Err(Invalid("Confirm replacing the edited Shutdown step."));
                }
                step.origin = Origin::Auto(source_id);
                step.action = close_action(path);
            }
            Ok(())
        })
    }

    fn change<T>(
        &mut self,
        apply: impl FnOnce(&mut Self) -> Result<T, Invalid>,
    ) -> Result<T, Invalid> {
        self.validate()?;
        let mut draft = self.clone();
        let result = apply(&mut draft)?;
        draft.validate()?;
        *self = draft;
        Ok(result)
    }

    fn step_index(&self, direction: Direction, id: Uuid) -> Result<usize, Invalid> {
        self.steps(direction)
            .iter()
            .position(|step| step.id == id)
            .ok_or(Invalid("Unknown step for this profile and direction."))
    }

    fn steps_mut(&mut self, direction: Direction) -> &mut Vec<Step> {
        match direction {
            Direction::Launch => &mut self.launch,
            Direction::Shutdown => &mut self.shutdown,
        }
    }

    fn detach(&mut self, source: Uuid) {
        self.suppressed.remove(&source);
        self.shutdown.retain_mut(|step| match step.origin {
            Origin::Auto(id) if id == source => false,
            Origin::Edited(id) if id == source => {
                step.origin = Origin::Manual;
                true
            }
            Origin::Auto(_) | Origin::Edited(_) | Origin::Manual => true,
        });
    }
}

fn new_auto_close(source: Uuid, path: &str) -> Step {
    Step {
        id: Uuid::new_v4(),
        action: close_action(path),
        origin: Origin::Auto(source),
    }
}

fn close_action(path: &str) -> Action {
    Action::CloseApp { path: path.into() }
}

fn validate_name(name: &str) -> Result<(), Invalid> {
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Invalid("A profile name must contain 1 to 80 characters."));
    }
    Ok(())
}

fn validate_action(action: &Action) -> Result<(), Invalid> {
    match action {
        Action::StartApp { path, wait, .. } => {
            validate_path(path)?;
            match wait {
                Wait::None => Ok(()),
                Wait::Delay(ms) => validate_delay(*ms),
                Wait::Window(ms) if (1_000..=300_000).contains(ms) => Ok(()),
                Wait::Window(_) => Err(Invalid("Window timeout must be 1 to 300 seconds.")),
            }
        }
        Action::CloseApp { path } => validate_path(path),
        Action::Delay { ms } => validate_delay(*ms),
        Action::SetPlayback {
            endpoint_id,
            volume_percent,
            ..
        }
        | Action::SetRecording {
            endpoint_id,
            volume_percent,
            ..
        } => {
            if endpoint_id.trim().is_empty() {
                return Err(Invalid("Choose an audio endpoint."));
            }
            if volume_percent.is_some_and(|value| value > 100) {
                return Err(Invalid("Device volume must be between 0 and 100%."));
            }
            Ok(())
        }
    }
}

fn validate_delay(ms: u32) -> Result<(), Invalid> {
    if !(1..=3_600_000).contains(&ms) {
        return Err(Invalid("Delay must be 1 to 3,600,000 milliseconds."));
    }
    Ok(())
}

pub fn validate_path(path: &str) -> Result<(), Invalid> {
    const ABSOLUTE: Invalid = Invalid("Use an absolute Windows drive path to an .exe file.");
    let (verbatim, path) = match path.strip_prefix(r"\\?\") {
        Some(path) => (true, path),
        None => (false, path),
    };
    // Verbatim paths require backslashes. Ordinary Windows paths accept either separator.
    let is_separator = |ch| ch == '\\' || (!verbatim && ch == '/');
    match path.as_bytes() {
        [drive, b':', separator, ..]
            if drive.is_ascii_alphabetic() && is_separator(char::from(*separator)) => {}
        _ => return Err(ABSOLUTE),
    }
    let mut filename = "";
    for component in path[3..].split(is_separator) {
        if component.is_empty()
            || component.ends_with(['.', ' '])
            || component
                .chars()
                .any(|ch| ch < ' ' || r#"<>:"/\|?*"#.contains(ch))
            || is_reserved_device(component)
        {
            return Err(Invalid("The Windows path contains an invalid component."));
        }
        filename = component;
    }
    let Some((stem, extension)) = filename.rsplit_once('.') else {
        return Err(ABSOLUTE);
    };
    if stem.is_empty() || !extension.eq_ignore_ascii_case("exe") {
        return Err(ABSOLUTE);
    }
    if ["launchy", "launchy-desktop"]
        .iter()
        .any(|name| stem.eq_ignore_ascii_case(name))
    {
        return Err(Invalid(
            "Launchy cannot start or close its own executables.",
        ));
    }
    Ok(())
}

fn is_reserved_device(component: &str) -> bool {
    let name = component
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ');
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
        .iter()
        .any(|device| name.eq_ignore_ascii_case(device))
    {
        return true;
    }
    name.split_at_checked(3).is_some_and(|(prefix, number)| {
        (prefix.eq_ignore_ascii_case("COM") || prefix.eq_ignore_ascii_case("LPT"))
            && matches!(
                number,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
    })
}
