use std::time::Duration;

use launchy_core::{Change, Code, Endpoint, Failure, Flow};

pub(super) fn active_endpoint<E>(
    id: String,
    with_label: bool,
    read_label: impl FnOnce() -> Result<String, E>,
) -> Result<Endpoint, E> {
    // Reading properties may require more access than enumerating endpoint IDs.
    let label = if with_label {
        read_label()?
    } else {
        String::new()
    };
    Ok(Endpoint { id, label })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Console,
    Multimedia,
}

pub(super) trait Backend {
    fn endpoints(&mut self, flow: Flow) -> Result<Vec<Endpoint>, Failure>;
    fn default_id(&mut self, flow: Flow, role: Role) -> Result<Option<String>, Failure>;
    fn prepare_write(&mut self) -> Result<(), Failure>;
    fn write_default(&mut self, role: Role, id: &str) -> Result<(), Failure>;
    fn set_volume(&mut self, id: &str, scalar: f32) -> Result<Change, Failure>;
}

pub(super) fn set_device(
    backend: &mut impl Backend,
    flow: Flow,
    id: &str,
    volume_percent: Option<u8>,
    wait: impl FnMut(Duration),
) -> Result<Change, Failure> {
    let defaults = set_default(backend, flow, id, wait)?;
    let Some(percent) = volume_percent else {
        return Ok(defaults);
    };
    match backend.set_volume(id, f32::from(percent) / 100.0) {
        Ok(Change::AlreadySatisfied) => Ok(defaults),
        Err(error) if defaults == Change::Done => Err(Failure::new(
            Code::AudioPartial,
            format!(
                "The default device changed, but setting its volume to {percent}% failed. {error}"
            ),
        )),
        result => result,
    }
}

fn set_default(
    backend: &mut impl Backend,
    flow: Flow,
    id: &str,
    mut wait: impl FnMut(Duration),
) -> Result<Change, Failure> {
    if !backend
        .endpoints(flow)?
        .iter()
        .any(|endpoint| endpoint.id == id)
    {
        return Err(Failure::new(
            Code::DeviceUnavailable,
            "The selected audio device is unavailable. Reconnect it or choose another device.",
        ));
    }

    let pending = mismatches(backend, flow, id)?;
    if pending.is_empty() {
        return Ok(Change::AlreadySatisfied);
    }
    backend.prepare_write()?;
    for (accepted, &role) in pending.iter().enumerate() {
        if let Err(error) = backend.write_default(role, id) {
            return if accepted == 0 {
                Err(error)
            } else {
                Err(partial(
                    &pending[..accepted],
                    format!("The {role:?} write failed. {error}"),
                ))
            };
        }
    }

    let verify = |backend: &mut _| {
        mismatches(backend, flow, id)
            .map_err(|error| partial(&pending, format!("Verification failed. {error}")))
    };
    let mut remaining = verify(backend)?;
    for _ in 0..10 {
        if remaining.is_empty() {
            return Ok(Change::Done);
        }
        wait(Duration::from_millis(50));
        remaining = verify(backend)?;
    }
    if remaining.is_empty() {
        return Ok(Change::Done);
    }
    Err(partial(
        &pending,
        format!(
            "Windows did not report the requested default for {}.",
            role_names(&remaining)
        ),
    ))
}

fn mismatches(backend: &mut impl Backend, flow: Flow, id: &str) -> Result<Vec<Role>, Failure> {
    let mut pending = Vec::with_capacity(2);
    for role in [Role::Console, Role::Multimedia] {
        if backend.default_id(flow, role)?.as_deref() != Some(id) {
            pending.push(role);
        }
    }
    Ok(pending)
}

fn role_names(roles: &[Role]) -> &'static str {
    match roles {
        [Role::Console] => "Console",
        [Role::Multimedia] => "Multimedia",
        _ => "Console and Multimedia",
    }
}

fn partial(accepted: &[Role], detail: String) -> Failure {
    Failure::new(
        Code::AudioPartial,
        format!(
            "Audio defaults may have changed for {}. {detail} Check Windows sound settings before retrying.",
            role_names(accepted),
        ),
    )
}

#[cfg(test)]
#[path = "../../tests/audio/algorithm.rs"]
mod algorithm_tests;
