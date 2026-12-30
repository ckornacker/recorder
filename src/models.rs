//! Model choices shared by inference, the CLI and desktop frontends.
use crate::{Language, Settings, assets::MANIFEST};
use clap::ValueEnum;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Profile {
    Lightweight,
    #[default]
    Recommended,
    HighAccuracy,
}

impl Profile {
    pub fn title(self) -> &'static str {
        match self {
            Self::Lightweight => "Lightweight",
            Self::Recommended => "Recommended",
            Self::HighAccuracy => "High Accuracy",
        }
    }

    fn asr(self) -> AsrModel {
        match self {
            Self::Lightweight => AsrModel::Cohere2Nano,
            Self::Recommended => AsrModel::Cohere2,
            Self::HighAccuracy => AsrModel::Cohere2F16,
        }
    }

    fn writer(self) -> SummaryModel {
        match self {
            Self::Lightweight => SummaryModel::Qwen3_5_4b,
            Self::Recommended => SummaryModel::Gemma4E4b,
            Self::HighAccuracy => SummaryModel::Qwen4_35bA3b,
        }
    }

    fn reviewer(self) -> Option<SummaryModel> {
        match self {
            Self::Lightweight => None,
            Self::Recommended => Some(SummaryModel::Qwen3_5_9b),
            Self::HighAccuracy => Some(SummaryModel::Qwen4_35bA3b),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AsrModel {
    /// Cohere Transcribe 2 Nano · Q8
    Cohere2Nano,
    /// Cohere Transcribe 2 · Q8
    Cohere2,
    /// Cohere Transcribe 2 · F16
    Cohere2F16,
    /// Whisper large-v3-turbo · Q8
    WhisperTurbo,
}

impl AsrModel {
    pub fn title(self) -> &'static str {
        match self {
            Self::Cohere2Nano => "Cohere Transcribe 2 Nano · Q8",
            Self::Cohere2 => "Cohere Transcribe 2 · Q8",
            Self::Cohere2F16 => "Cohere Transcribe 2 · F16",
            Self::WhisperTurbo => "Whisper large-v3-turbo · Q8",
        }
    }

    /// Key of the weights in `assets.json`.
    pub(crate) fn asset(self) -> &'static str {
        match self {
            Self::Cohere2Nano => "cohere2-nano",
            Self::Cohere2 => "cohere2",
            Self::Cohere2F16 => "cohere2-f16",
            Self::WhisperTurbo => "whisper-turbo",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SummaryModel {
    /// Qwen3.5 4B
    #[value(name = "qwen3.5-4b")]
    #[serde(rename = "qwen3.5-4b")]
    Qwen3_5_4b,
    /// Qwen3.5 9B
    #[value(name = "qwen3.5-9b")]
    #[serde(rename = "qwen3.5-9b")]
    Qwen3_5_9b,
    /// Gemma 4 E4B IT
    Gemma4E4b,
    /// Qwen4 35B-A3B
    #[value(name = "qwen4-35b-a3b")]
    #[serde(rename = "qwen4-35b-a3b")]
    Qwen4_35bA3b,
}

impl SummaryModel {
    pub fn title(self) -> &'static str {
        match self {
            Self::Qwen3_5_4b => "Qwen3.5 4B · Q4_K_M",
            Self::Qwen3_5_9b => "Qwen3.5 9B · Q4_K_M",
            Self::Gemma4E4b => "Gemma 4 E4B IT · Q4_K_M",
            Self::Qwen4_35bA3b => "Qwen4 35B-A3B · Q4_K_M",
        }
    }

    /// Keys of the weights in `assets.json`. llama.cpp loads the first part
    /// and finds the others beside it.
    pub(crate) fn assets(self) -> &'static [&'static str] {
        match self {
            Self::Qwen3_5_4b => &["qwen3.5-4b"],
            Self::Qwen3_5_9b => &["qwen3.5-9b"],
            Self::Gemma4E4b => &["gemma4-e4b"],
            Self::Qwen4_35bA3b => &["qwen4-35b-a3b-1", "qwen4-35b-a3b-2"],
        }
    }
}

impl Settings {
    pub(crate) fn asr(&self) -> AsrModel {
        self.asr_model.unwrap_or(self.profile.asr())
    }

    pub(crate) fn writer(&self) -> SummaryModel {
        self.summary_model.unwrap_or(self.profile.writer())
    }

    /// An explicit notes model handles every step itself.
    pub(crate) fn reviewer(&self) -> Option<SummaryModel> {
        match self.summary_model {
            Some(_) => None,
            None => self.profile.reviewer(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ProfileInfo {
    pub title: &'static str,
    pub asr: AsrModel,
    pub summary: SummaryModel,
    pub reviewer: Option<SummaryModel>,
    /// Size of all weights with both exports enabled.
    pub bytes: u64,
}

impl From<Profile> for ProfileInfo {
    fn from(profile: Profile) -> Self {
        let (asr, summary, reviewer) = (profile.asr(), profile.writer(), profile.reviewer());
        // The reviewer can share its files with the writer.
        let mut assets = BTreeSet::from([asr.asset(), "vad", "diarizer"]);
        assets.extend(summary.assets());
        assets.extend(reviewer.iter().flat_map(|model| model.assets()));
        Self {
            title: profile.title(),
            asr,
            summary,
            reviewer,
            bytes: assets.into_iter().map(|key| MANIFEST[key].size).sum(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Capabilities {
    /// Compiled capture implementation. Does not probe hardware or permissions.
    pub capture_backend: Option<&'static str>,
    pub profiles: BTreeMap<Profile, ProfileInfo>,
    pub asr_models: BTreeMap<AsrModel, &'static str>,
    pub summary_models: BTreeMap<SummaryModel, &'static str>,
    /// Choices besides `auto` for both the spoken and the notes language.
    pub languages: BTreeMap<Language, &'static str>,
}

/// Describe the built-in choices without touching the model cache.
pub fn capabilities() -> Capabilities {
    fn describe<K: ValueEnum + Copy + Ord, V>(value: impl Fn(K) -> V) -> BTreeMap<K, V> {
        K::value_variants().iter().map(|&k| (k, value(k))).collect()
    }
    let mut languages = describe(Language::title);
    languages.remove(&Language::Auto);
    Capabilities {
        capture_backend: match std::env::consts::OS {
            "linux" => Some("pipewire"),
            "macos" => Some("coreaudio"),
            _ => None,
        },
        profiles: describe(ProfileInfo::from),
        asr_models: describe(AsrModel::title),
        summary_models: describe(SummaryModel::title),
        languages,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_and_notes_models_can_be_overridden_independently() {
        use AsrModel::*;
        use SummaryModel::*;
        for (profile, asr_model, summary_model, expected) in [
            (
                Profile::Recommended,
                Some(Cohere2Nano),
                None,
                (Cohere2Nano, Gemma4E4b, Some(Qwen3_5_9b)),
            ),
            (
                Profile::HighAccuracy,
                None,
                None,
                (Cohere2F16, Qwen4_35bA3b, Some(Qwen4_35bA3b)),
            ),
            (
                Profile::Lightweight,
                Some(WhisperTurbo),
                Some(Qwen3_5_9b),
                (WhisperTurbo, Qwen3_5_9b, None),
            ),
            (
                Profile::Lightweight,
                None,
                None,
                (Cohere2Nano, Qwen3_5_4b, None),
            ),
        ] {
            let settings = Settings {
                profile,
                asr_model,
                summary_model,
                ..Settings::new("cache")
            };
            assert_eq!(
                (settings.asr(), settings.writer(), settings.reviewer()),
                expected
            );
        }
    }

    #[test]
    fn an_explicit_notes_model_disables_the_reviewer() {
        for &profile in Profile::value_variants() {
            for &model in SummaryModel::value_variants() {
                let settings = Settings {
                    profile,
                    summary_model: Some(model),
                    ..Settings::new("cache")
                };
                assert_eq!((settings.writer(), settings.reviewer()), (model, None));
            }
        }
    }

    #[test]
    fn every_model_has_pinned_assets() {
        for model in AsrModel::value_variants() {
            assert!(MANIFEST.contains_key(model.asset()));
        }
        for key in SummaryModel::value_variants()
            .iter()
            .flat_map(|m| m.assets())
        {
            assert!(MANIFEST.contains_key(*key));
        }
    }
}
