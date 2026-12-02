// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Wake models installed by this device's owner, and its local voice preference.

use std::path::{Path, PathBuf};

pub struct Choice {
    pub id: String,
    pub phrase: String,
    pub device_name: String,
    manifest: PathBuf,
}

impl Choice {
    fn read(dir: &Path) -> Option<Self> {
        let id = dir.file_name()?.to_str()?.to_owned();
        if id.is_empty()
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return None;
        }
        let manifest = dir.join(format!("{id}.json"));
        let data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest).ok()?).ok()?;
        // A downloaded package can reference only a model file beside its manifest.
        let filename = data.get("model")?.as_str()?;
        if Path::new(filename).file_name()?.to_str()? != filename
            || !filename.ends_with(".tflite")
            || !dir.join(filename).is_file()
        {
            return None;
        }
        let phrase = data.get("wake_word")?.as_str()?.trim().to_owned();
        let device_name = data
            .get("device_name")
            .and_then(|v| v.as_str())
            .unwrap_or(&phrase)
            .trim()
            .to_owned();
        if data.get("version")?.as_u64()? != 2
            || [&phrase, &device_name]
                .iter()
                .any(|s| s.is_empty() || s.chars().count() > 48 || s.chars().any(char::is_control))
        {
            return None;
        }
        Some(Self {
            id,
            phrase,
            device_name,
            manifest,
        })
    }

    pub fn load(&self, mut config: wakeword::DetectorConfig) -> Result<wakeword::Model, String> {
        let model = wakeword::Model::load(&self.manifest).map_err(|e| e.to_string())?;
        config.cutoff = None;
        wakeword::Detector::new(&model, &config).map_err(|e| e.to_string())?;
        Ok(model)
    }
}

pub fn installed(settings: &crate::settings::Settings) -> Vec<Choice> {
    let Some(dir) = settings.path.parent() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir.join("wakewords")) else {
        return Vec::new();
    };
    let mut choices: Vec<_> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|ty| ty.is_dir()))
        .filter_map(|entry| Choice::read(&entry.path()))
        .collect();
    choices.sort_by(|a, b| {
        a.device_name
            .to_lowercase()
            .cmp(&b.device_name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    choices
}

pub fn selected(settings: &crate::settings::Settings) -> Option<Choice> {
    let id = settings.wake_choice()?;
    installed(settings)
        .into_iter()
        .find(|choice| choice.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn two_devices_keep_independent_choices_and_fall_back_after_removal() {
        let root = std::env::temp_dir().join(format!("wake-choices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let character =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../characters/alfred/wakeword");
        for (device, id, phrase) in [
            ("coast", "wake_laguna", "Ehi Laguna"),
            ("mountain", "wake_cedro", "Ciao Cedro"),
        ] {
            let state = root.join(device);
            let settings = Settings::in_dir(&state);
            assert!(installed(&settings).is_empty());
            assert!(selected(&settings).is_none());
            let dir = state.join("wakewords").join(id);
            std::fs::create_dir_all(&dir).unwrap();
            let mut data: serde_json::Value =
                serde_json::from_slice(&std::fs::read(character.join("okay_alfred.json")).unwrap())
                    .unwrap();
            data["wake_word"] = phrase.into();
            data["model"] = "model.tflite".into();
            std::fs::write(dir.join(format!("{id}.json")), data.to_string()).unwrap();
            std::fs::copy(
                character.join("okay_alfred.tflite"),
                dir.join("model.tflite"),
            )
            .unwrap();
            settings.save_wake_choice(id).unwrap();
            let selected = selected(&Settings::in_dir(&state)).unwrap();
            assert_eq!(selected.id, id);
            assert_eq!(selected.device_name, phrase);
            assert_eq!(
                selected
                    .load(wakeword::DetectorConfig::default())
                    .unwrap()
                    .phrase(),
                phrase
            );
        }
        let coast = Settings::in_dir(&root.join("coast"));
        let mountain = Settings::in_dir(&root.join("mountain"));
        assert_eq!(selected(&coast).unwrap().phrase, "Ehi Laguna");
        assert_eq!(selected(&mountain).unwrap().phrase, "Ciao Cedro");
        std::fs::remove_dir_all(root.join("coast/wakewords/wake_laguna")).unwrap();
        assert!(selected(&coast).is_none());
        assert_eq!(selected(&mountain).unwrap().phrase, "Ciao Cedro");
        std::fs::remove_dir_all(root).unwrap();
    }
}
