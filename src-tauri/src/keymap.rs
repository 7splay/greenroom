//! Persisted keyboard-to-controller mapping (`keymap.json`, 0600).

use crate::xbox::log;
use crate::xbox::storage::Store;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const KEYMAP_FILE: &str = "keymap.json";
pub const KEYMAP_VERSION: u32 = 1;

const DEFAULTS: &[(&str, Option<&str>)] = &[
    ("lsUp", Some("KeyW")),
    ("lsLeft", Some("KeyA")),
    ("lsDown", Some("KeyS")),
    ("lsRight", Some("KeyD")),
    ("rsUp", Some("KeyI")),
    ("rsLeft", Some("KeyJ")),
    ("rsDown", Some("KeyK")),
    ("rsRight", Some("KeyL")),
    ("lt", Some("ShiftLeft")),
    ("rt", Some("Semicolon")),
    ("lb", Some("BracketLeft")),
    ("rb", Some("BracketRight")),
    ("dpadUp", Some("ArrowUp")),
    ("dpadDown", Some("ArrowDown")),
    ("dpadLeft", Some("ArrowLeft")),
    ("dpadRight", Some("ArrowRight")),
    ("a", Some("Space")),
    ("b", Some("KeyB")),
    ("x", Some("KeyX")),
    ("y", Some("KeyY")),
    ("nexus", Some("KeyN")),
    ("view", Some("KeyV")),
    ("menu", Some("KeyM")),
    ("lsClick", None),
    ("rsClick", None),
    ("toggle", Some("F8")),
    ("badge", Some("F9")),
];

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KeymapData {
    pub version: u32,
    pub bindings: BTreeMap<String, Option<String>>,
}

impl Default for KeymapData {
    fn default() -> Self {
        Self {
            version: KEYMAP_VERSION,
            bindings: default_bindings(),
        }
    }
}

pub fn default_bindings() -> BTreeMap<String, Option<String>> {
    DEFAULTS
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.map(str::to_string)))
        .collect()
}

fn is_reserved_code(code: &str) -> bool {
    code.trim().is_empty() || code == "Escape"
}

impl KeymapData {
    pub fn load(store: &Store) -> Self {
        match store.load::<KeymapData>(KEYMAP_FILE) {
            Ok(Some(data)) => data.sanitize(),
            Ok(None) => Self::default(),
            Err(error) => {
                log::write(format!("keymap: {error}; using defaults"));
                Self::default()
            }
        }
    }

    pub fn sanitize(self) -> Self {
        if self.version != KEYMAP_VERSION {
            return Self::default();
        }
        let mut next = default_bindings();
        let mut used = HashSet::new();

        for (action, default_code) in DEFAULTS {
            let key = (*action).to_string();
            if let Some(entry) = self.bindings.get(&key) {
                match entry {
                    None => {
                        next.insert(key, None);
                    }
                    Some(code) if !is_reserved_code(code) && used.insert(code.clone()) => {
                        next.insert(key, Some(code.clone()));
                    }
                    Some(_) => {
                        if let Some(def) = default_code {
                            let def_str = (*def).to_string();
                            if used.insert(def_str.clone()) {
                                next.insert(key, Some(def_str));
                            } else {
                                next.insert(key, None);
                            }
                        } else {
                            next.insert(key, None);
                        }
                    }
                }
            }
        }

        // Deduplicate any untouched defaults against custom keys.
        for (action, _) in DEFAULTS {
            let key = (*action).to_string();
            if !self.bindings.contains_key(&key) {
                if let Some(Some(def)) = next.get(&key).cloned() {
                    if !used.insert(def) {
                        next.insert(key, None);
                    }
                }
            }
        }

        Self {
            version: KEYMAP_VERSION,
            bindings: next,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_unique_and_complete() {
        let map = KeymapData::default();
        assert_eq!(map.version, KEYMAP_VERSION);
        assert_eq!(map.bindings.len(), DEFAULTS.len());
        let bound: Vec<_> = map.bindings.values().flatten().collect();
        let unique: HashSet<_> = bound.iter().collect();
        assert_eq!(bound.len(), unique.len());
        assert_eq!(map.bindings.get("lsClick"), Some(&None));
        assert_eq!(map.bindings.get("toggle"), Some(&Some("F8".into())));
        assert_eq!(map.bindings.get("badge"), Some(&Some("F9".into())));
    }

    #[test]
    fn sanitize_rejects_old_version_and_reserved_escape() {
        let old = KeymapData {
            version: 0,
            bindings: BTreeMap::from([("a".into(), Some("KeyQ".into()))]),
        }
        .sanitize();
        assert_eq!(old, KeymapData::default());

        let mut custom = default_bindings();
        custom.insert("a".into(), Some("Escape".into()));
        custom.insert("lsClick".into(), Some("KeyQ".into()));
        custom.insert("b".into(), None);
        let cleaned = KeymapData {
            version: KEYMAP_VERSION,
            bindings: custom,
        }
        .sanitize();
        assert_eq!(cleaned.bindings.get("a"), Some(&Some("Space".into())));
        assert_eq!(cleaned.bindings.get("lsClick"), Some(&Some("KeyQ".into())));
        assert_eq!(cleaned.bindings.get("b"), Some(&None));
    }
}
