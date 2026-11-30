//! What each server profile is, declared once (#1349).
//!
//! A profile's name, what its server does, the settings row it runs, the request that warms its
//! GPU kernels and the model its low-latency standby needs are entries of [`PROFILES`], not
//! branches on the profile in the server, its settings and its warm-up. A new profile is a variant
//! of [`Profile`] and one entry here; the servers' slots, the settings' rows and the lists of
//! profiles follow the table.

use crate::settings::Profile;

/// What a profile's server does with its model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    /// Speech synthesis (TTS): a speech server, whose audio listener is told to its owner.
    Synthesis,
    /// Speech recognition (ASR), with voice activity detection and, when asked, diarization.
    Recognition,
}

impl Capability {
    /// The tasks `/v1/models` must list for the server's models, apart from diarization.
    pub fn tasks(self) -> &'static [&'static str] {
        match self {
            Capability::Synthesis => &["synthesis"],
            Capability::Recognition => &["recognition", "detection"],
        }
    }
}

/// The one discarded request after the server came up on a GPU ([`crate::warmup`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarmUp {
    /// None: no voice is known to be accepted.
    Nothing,
    /// Speaks `text` in `language` when the synthesis model runs on a GPU.
    Speak { text: &'static str, language: &'static str },
    /// Transcribes six seconds of quiet noise when the recognition model runs on a GPU.
    Transcribe,
}

/// One profile, as the servers, the settings and the warm-up read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpeechProfileSpec {
    pub profile: Profile,
    /// The name the settings file, the requests and the state use.
    pub name: &'static str,
    pub capability: Capability,
    /// The settings row the server runs: its own, or another profile's (Listening's runs the
    /// `asr` one, #1242).
    pub settings_row: Profile,
    pub warm_up: WarmUp,
    /// The model architecture the low-latency standby needs (`speech_server_low_latency_requires_gpu_irodori`
    /// otherwise), or None when the profile may not have one.
    pub low_latency: Option<&'static str>,
}

/// A sentence of this length is what builds the kernels: on an RTX 3060 Ti with an empty
/// cache a one-syllable request took 0.08 s and the next sentence still waited 8 s.
const JAPANESE_WARM_UP: &str = "こんにちは、今日はよろしくお願いします。";

/// The profiles, in the order of [`Profile`]'s variants: the order of the state and of the
/// settings file.
pub const PROFILES: [SpeechProfileSpec; 4] = [
    SpeechProfileSpec {
        profile: Profile::Japanese,
        name: "japanese",
        capability: Capability::Synthesis,
        settings_row: Profile::Japanese,
        warm_up: WarmUp::Speak { text: JAPANESE_WARM_UP, language: "ja" },
        low_latency: Some("irodori-tts"),
    },
    SpeechProfileSpec {
        profile: Profile::Multilingual,
        name: "multilingual",
        capability: Capability::Synthesis,
        settings_row: Profile::Multilingual,
        warm_up: WarmUp::Nothing,
        low_latency: None,
    },
    SpeechProfileSpec {
        profile: Profile::Asr,
        name: "asr",
        capability: Capability::Recognition,
        settings_row: Profile::Asr,
        warm_up: WarmUp::Transcribe,
        low_latency: None,
    },
    // Listening's recognition server, started only when Listening has a model of its own (#1242).
    SpeechProfileSpec {
        profile: Profile::AsrListening,
        name: "asr_listening",
        capability: Capability::Recognition,
        settings_row: Profile::Asr,
        warm_up: WarmUp::Transcribe,
        low_latency: None,
    },
];

/// The number of profiles with a settings row of their own.
const SETTINGS_ROWS: usize = {
    let mut count = 0;
    let mut i = 0;
    while i < PROFILES.len() {
        if PROFILES[i].settings_row as usize == PROFILES[i].profile as usize {
            count += 1;
        }
        i += 1;
    }
    count
};

/// Every profile, in [`PROFILES`] order.
pub(crate) const ALL: [Profile; PROFILES.len()] = {
    let mut all = [Profile::Japanese; PROFILES.len()];
    let mut i = 0;
    while i < PROFILES.len() {
        all[i] = PROFILES[i].profile;
        i += 1;
    }
    all
};

/// The profiles with a settings row of their own, in [`PROFILES`] order: the rows of the settings
/// file.
pub(crate) const SETTINGS: [Profile; SETTINGS_ROWS] = {
    let mut rows = [Profile::Japanese; SETTINGS_ROWS];
    let (mut i, mut row) = (0, 0);
    while i < PROFILES.len() {
        if PROFILES[i].settings_row as usize == PROFILES[i].profile as usize {
            rows[row] = PROFILES[i].profile;
            row += 1;
        }
        i += 1;
    }
    rows
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_profile_is_declared_once_at_its_own_place() {
        for (place, spec) in PROFILES.iter().enumerate() {
            assert_eq!(spec.profile as usize, place, "{}", spec.name);
            assert_eq!(spec.profile.spec(), spec);
            assert_eq!(Profile::from_name(spec.name), Ok(spec.profile));
        }
        assert_eq!(ALL, [Profile::Japanese, Profile::Multilingual, Profile::Asr, Profile::AsrListening]);
        // A row of the settings file is a profile's own, at the same place as before.
        assert_eq!(SETTINGS, [Profile::Japanese, Profile::Multilingual, Profile::Asr]);
        for (place, profile) in SETTINGS.iter().enumerate() {
            assert_eq!(*profile as usize, place);
        }
        for spec in &PROFILES {
            assert!(SETTINGS.contains(&spec.settings_row), "{}", spec.name);
        }
    }

    #[test]
    fn the_profiles_keep_what_each_one_did() {
        let names: Vec<&str> = PROFILES.iter().map(|spec| spec.name).collect();
        assert_eq!(names, ["japanese", "multilingual", "asr", "asr_listening"]);
        let recognizers: Vec<Profile> = ALL.into_iter().filter(|profile| profile.recognizes()).collect();
        assert_eq!(recognizers, [Profile::Asr, Profile::AsrListening]);
        assert_eq!(Profile::AsrListening.settings_row(), Profile::Asr);
        // Only Japanese has a voice known to be accepted, and only Irodori-TTS a standby.
        assert_eq!(
            Profile::Japanese.spec().warm_up,
            WarmUp::Speak { text: "こんにちは、今日はよろしくお願いします。", language: "ja" }
        );
        assert_eq!(Profile::Multilingual.spec().warm_up, WarmUp::Nothing);
        let standby: Vec<(Profile, &str)> =
            PROFILES.iter().filter_map(|spec| spec.low_latency.map(|arch| (spec.profile, arch))).collect();
        assert_eq!(standby, [(Profile::Japanese, "irodori-tts")]);
    }
}
