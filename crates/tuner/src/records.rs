//! Tuning results on disk. They stay on this computer.

use crate::{Session, Setup};
use backbone_schemas::{Placement, Profile};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, fs, io, path::Path};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub setup: Setup,
    pub sessions: Vec<Session>,
    pub tokens_per_second: f64,
    pub context_tokens: u32,
    /// ISO date, in UTC.
    pub date: String,
}

/// Results by [`key`].
#[derive(Debug, Serialize, Deserialize)]
pub struct Records<R = Record>(BTreeMap<String, R>);

/// How long images took in normal use, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImageRecord {
    pub runs: Vec<ImageRun>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageRun {
    pub loading_seconds: f64,
    pub drawing_seconds: f64,
    pub finishing_seconds: f64,
    /// ISO date, in UTC.
    pub date: String,
}

impl ImageRun {
    pub fn seconds(&self) -> f64 {
        self.loading_seconds + self.drawing_seconds + self.finishing_seconds
    }
}

impl ImageRecord {
    const KEPT: usize = 5;

    pub fn add(&mut self, run: ImageRun) {
        self.runs.push(run);
        self.runs.drain(..self.runs.len().saturating_sub(Self::KEPT));
    }

    /// The run with the median time. Of an even number, the slower of the two in the middle.
    pub fn typical(&self) -> Option<&ImageRun> {
        let mut runs: Vec<&ImageRun> = self.runs.iter().collect();
        runs.sort_by(|a, b| a.seconds().total_cmp(&b.seconds()));
        runs.get(runs.len() / 2).copied()
    }
}

/// Everything that makes an old result wrong when it changes. `place` is where the planner put the
/// model: what was measured while the GPU was busy says nothing about the GPU. `layers_in_ram` is the part
/// of a mixture-of-experts model that is not on the card.
pub fn key(
    profile: &Profile,
    place: &Placement,
    layers_in_ram: u32,
    engine: &str,
    model: &str,
    variant: &str,
) -> String {
    let place = match place {
        Placement::Cpu => "the CPU".into(),
        // By name, because equal cards are equally fast.
        Placement::Gpu { devices } => {
            let names = devices.iter().map(|id| {
                profile.devices.iter().find(|d| d.id == *id).map_or(id.as_str(), |d| d.name.as_str())
            });
            let names = names.collect::<Vec<_>>().join(" + ");
            // As before for everything that is wholly on the card, so that old results stay valid.
            if layers_in_ram == 0 { names } else { format!("{names} with {layers_in_ram} layers in RAM") }
        }
    };
    let mut parts =
        vec![format!("{model}:{variant}"), engine.into(), format!("on {place}"), profile.cpu.name.clone()];
    parts.extend(profile.devices.iter().map(|d| match &d.driver {
        Some(driver) => format!("{} driver {driver}", d.name),
        None => d.name.clone(),
    }));
    parts.join(" | ")
}

impl<R: Serialize + DeserializeOwned> Records<R> {
    /// A missing or unreadable file means that nothing has been measured. Measuring can be repeated.
    pub fn load(path: &Path) -> Records<R> {
        let saved = fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok());
        saved.unwrap_or(Records(BTreeMap::new()))
    }

    pub fn get(&self, key: &str) -> Option<&R> {
        self.0.get(key)
    }

    pub fn save(&mut self, path: &Path, key: String, record: R) -> io::Result<()> {
        self.0.insert(key, record);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let fresh = path.with_extension("json.new");
        fs::write(&fresh, serde_json::to_vec_pretty(self)?)?;
        fs::rename(fresh, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sample;
    use backbone_schemas::Document;

    #[test]
    fn a_result_survives_until_the_hardware_or_engine_changes() {
        let text = include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let mut profile = Profile::from_json(text).unwrap();
        let dir = std::env::temp_dir().join(format!("backbone-tuner-{}", std::process::id()));
        let file = dir.join("tuning.json");
        let record = Record {
            setup: Setup { threads: Some(4), ..Default::default() },
            sessions: vec![Session(vec![Sample { prompt_seconds: 0.5, tokens_per_second: 40.0 }])],
            tokens_per_second: 40.0,
            context_tokens: 8192,
            date: "2026-12-22".into(),
        };
        let gpu = Placement::Gpu { devices: vec!["gpu0".into()] };
        let k = key(&profile, &gpu, 0, "llama.cpp b1", "m", "v");
        let load = || Records::<Record>::load(&file);
        load().save(&file, k.clone(), record.clone()).unwrap();
        assert_eq!(load().get(&k), Some(&record));
        assert!(load().get(&key(&profile, &gpu, 0, "llama.cpp b2", "m", "v")).is_none());
        assert!(load().get(&key(&profile, &gpu, 20, "llama.cpp b1", "m", "v")).is_none());
        assert!(load().get(&key(&profile, &Placement::Cpu, 0, "llama.cpp b1", "m", "v")).is_none());
        profile.devices[0].driver = Some("new".into());
        assert!(load().get(&key(&profile, &gpu, 0, "llama.cpp b1", "m", "v")).is_none());
        fs::write(&file, "broken").unwrap();
        assert!(load().get(&k).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_typical_image_is_the_median_of_the_last_five() {
        let mut r = ImageRecord::default();
        assert_eq!(r.typical(), None);
        for drawing_seconds in [900.0, 20.0, 60.0, 21.0, 22.0, 23.0] {
            let date = "2026-12-23".to_string();
            r.add(ImageRun { loading_seconds: 1.0, drawing_seconds, finishing_seconds: 2.0, date });
        }
        assert_eq!((r.runs.len(), r.typical().unwrap().seconds()), (5, 25.0));
    }
}
