use crate::Uuid;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Launch,
    Shutdown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnError {
    #[default]
    Continue,
    Stop,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum IfRunning {
    #[default]
    Skip,
    StartAnother,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Wait {
    #[default]
    None,
    Delay(u32),
    Window(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum Action {
    StartApp {
        path: String,
        if_running: IfRunning,
        wait: Wait,
    },
    CloseApp {
        path: String,
    },
    Delay {
        ms: u32,
    },
    SetPlayback {
        endpoint_id: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        volume_percent: Option<u8>,
    },
    SetRecording {
        endpoint_id: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        volume_percent: Option<u8>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Origin {
    Auto(Uuid),
    Edited(Uuid),
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub id: Uuid,
    pub action: Action,
    pub origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Profile {
    pub id: Uuid,
    pub name: String,
    pub on_error: OnError,
    pub launch: Vec<Step>,
    pub shutdown: Vec<Step>,
    pub suppressed: BTreeSet<Uuid>,
}

impl<'de> Deserialize<'de> for Profile {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(remote = "Profile", deny_unknown_fields)]
        struct StoredProfile {
            id: Uuid,
            name: String,
            on_error: OnError,
            launch: Vec<Step>,
            shutdown: Vec<Step>,
            #[serde(deserialize_with = "unique_sources")]
            suppressed: BTreeSet<Uuid>,
        }
        let profile = StoredProfile::deserialize(decoder)?;
        profile.validate().map_err(serde::de::Error::custom)?;
        Ok(profile)
    }
}

fn unique_sources<'de, D: serde::Deserializer<'de>>(de: D) -> Result<BTreeSet<Uuid>, D::Error> {
    let ids = Vec::<Uuid>::deserialize(de)?;
    let count = ids.len();
    let set: BTreeSet<_> = ids.into_iter().collect();
    if set.len() != count {
        return Err(serde::de::Error::custom("Duplicate suppressed source"));
    }
    Ok(set)
}

impl Profile {
    pub fn steps(&self, direction: Direction) -> &[Step] {
        match direction {
            Direction::Launch => &self.launch,
            Direction::Shutdown => &self.shutdown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Invalid(pub &'static str);
