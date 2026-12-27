//! Shared by the foreground phone UI and the car service. Neither rewrites the other's settings.
use crate::composer::{ModelChoice, default_model_for};
use naron_proto::{Backend, types::ModelInfo};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Defaults {
    pub agent: Backend,
    pub model: String,
    pub effort: String,
}

impl Defaults {
    pub fn choice(&self, available: &[ModelInfo]) -> ModelChoice {
        let model = if self.model.is_empty() {
            default_model_for(self.agent, None)
        } else {
            &self.model
        };
        let mut choice = ModelChoice::new(self.agent, false, available, model, &self.effort);
        if !choice.efforts.contains(&choice.effort) {
            choice.effort = choice.efforts.first().cloned().unwrap_or_default();
        }
        choice
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub defaults: Option<Defaults>,
    pub chats: HashMap<String, String>,
}

static CACHE: Mutex<Option<(PathBuf, Profile)>> = Mutex::new(None);

fn access(dir: &Path, edit: Option<impl FnOnce(&mut Profile)>) -> std::io::Result<Profile> {
    let path = dir.join("car.json");
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.as_ref().is_none_or(|(p, _)| p != &path) {
        let value = match std::fs::read(&path) {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Profile::default(),
            Err(e) => return Err(e),
        };
        *cache = Some((path.clone(), value));
    }
    let (_, value) = cache.as_mut().unwrap();
    if let Some(edit) = edit {
        let mut next = value.clone();
        edit(&mut next);
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("car.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(&next)?)?;
        std::fs::rename(tmp, path)?;
        *value = next;
    }
    Ok(value.clone())
}

pub fn load(dir: Option<&Path>) -> Profile {
    dir.and_then(|dir| access(dir, None::<fn(&mut Profile)>).ok())
        .unwrap_or_default()
}

pub fn save(dir: Option<&Path>, defaults: Defaults) -> bool {
    dir.is_some_and(|dir| {
        access(
            dir,
            Some(|p: &mut Profile| {
                if p.defaults.as_ref() != Some(&defaults) {
                    p.chats.clear();
                    p.defaults = Some(defaults);
                }
            }),
        )
        .is_ok()
    })
}

pub fn remember(dir: &Path, target: String, id: String) -> bool {
    access(
        dir,
        Some(|p: &mut Profile| {
            p.chats.insert(target, id);
        }),
    )
    .is_ok()
}

#[test]
fn separate_chats_and_defaults_survive_a_reload() {
    let dir = std::env::temp_dir().join(format!("naron-car-profile-{}", std::process::id()));
    let defaults = Defaults {
        agent: Backend::Codex,
        model: String::new(),
        effort: "low".into(),
    };
    assert!(save(Some(&dir), defaults.clone()));
    assert!(remember(&dir, "phone".into(), "one".into()));
    assert!(remember(&dir, "desktop".into(), "two".into()));
    *CACHE.lock().unwrap() = None;
    let profile = load(Some(&dir));
    assert_eq!(profile.defaults, Some(defaults));
    assert_eq!(profile.chats["phone"], "one");
    assert_eq!(profile.chats["desktop"], "two");
    assert!(save(
        Some(&dir),
        Defaults {
            agent: Backend::Claude,
            ..Default::default()
        }
    ));
    assert!(load(Some(&dir)).chats.is_empty());
    std::fs::remove_file(dir.join("car.json")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
