//! The VOICEVOX voice models the app offers for in-app VOICEVOX (ADR-019): one entry per VVM
//! file, with the characters inside it.
//!
//! A VVM comes from a GitHub release of `VOICEVOX/voicevox_vvm`, not from Hugging Face: the
//! entry's revision is the commit of the release's tag, and [`VoicePack::release`] names the tag
//! the download addresses. The size and SHA-256 are the ones the release publishes.
//!
//! Each character carries what its own terms ask of the app: the credit to show, the page of its
//! terms and the restrictions the app applies. `TERMS.txt` of `voicevox_vvm` (0.16.1 to 0.17.1)
//! has no entry for Amehare Hau (雨晴はう), whose own terms forbid audio that VOICEVOX did not
//! generate directly, so that character carries [`NO_VOICE_CONVERSION`] (decision ★3 (a) of
//! 2026-11-29, Issue #1061). The terms pages were read on 2026-11-29; they may change without
//! notice, so the app links to them and does not copy them.

use crate::{Artifact, Model};

/// The target of the VOICEVOX voice models.
pub const VOICEVOX_TARGET: &str = "voicevox";
/// A character whose terms forbid passing its voice through voice conversion: speech in that voice
/// does not go into the running conversion.
pub const NO_VOICE_CONVERSION: &str = "no_voice_conversion";

/// The release the voice models come from.
pub const VVM_REPO: &str = "VOICEVOX/voicevox_vvm";
pub const VVM_RELEASE: &str = "0.17.1";
/// The commit of the tag `0.17.1` (published 2026-10-31).
pub const VVM_REVISION: &str = "2c47eb0db00acf5a6dbcc3a6e887d726f9b04d5d";
/// The common terms of every VOICEVOX voice model (`VOICEVOX 音声モデル 利用規約`).
pub const VVM_TERMS: &str = "https://github.com/VOICEVOX/voicevox_vvm/blob/2c47eb0db00acf5a6dbcc3a6e887d726f9b04d5d/TERMS.txt";

/// One style of a character that reads text: VOICEVOX's style id and its name, as the model's
/// metas write them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub id: u32,
    pub name: &'static str,
}

/// One character of a voice model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Character {
    /// VOICEVOX's id of the character (`speaker_uuid` in the model's metas).
    pub speaker_uuid: &'static str,
    /// The character's name as VOICEVOX writes it; a proper noun, the same in every language.
    pub name: &'static str,
    /// The credit its terms ask for, exactly.
    pub credit: &'static str,
    /// The page of its own terms.
    pub terms: &'static str,
    /// What the app holds the voice to: [`NO_VOICE_CONVERSION`].
    pub restrictions: &'static [&'static str],
    /// The styles of the character in this model that read text, in the model's order.
    pub styles: &'static [Style],
}

/// One VVM file and the characters in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoicePack {
    pub model: Model,
    /// The tag of the GitHub release the file is downloaded from.
    pub release: &'static str,
    pub characters: &'static [Character],
}

impl VoicePack {
    /// The restrictions of its characters, each once, in the order they first appear.
    pub fn restrictions(&self) -> Vec<&'static str> {
        let mut kinds = Vec::new();
        for kind in self.characters.iter().flat_map(|character| character.restrictions) {
            if !kinds.contains(kind) {
                kinds.push(*kind);
            }
        }
        kinds
    }

    /// The character a style id belongs to.
    pub fn character_of(&self, style: u32) -> Option<&'static Character> {
        self.characters.iter().find(|character| character.styles.iter().any(|s| s.id == style))
    }
}

const ZUNKO_TERMS: &str = "https://zunko.jp/con_ongen_kiyaku.html";

const fn style(id: u32, name: &'static str) -> Style {
    Style { id, name }
}

/// The voice models offered. The first is the representative pack under the standard terms
/// (decision ★3 (a) of 2026-11-23): 0.vvm, with four characters.
pub const VOICE_PACKS: &[VoicePack] = &[VoicePack {
    model: Model {
        id: "voicevox-vvm-0",
        target: VOICEVOX_TARGET,
        name: "VOICEVOX 0.vvm",
        provider: "VOICEVOX",
        repo: VVM_REPO,
        revision: VVM_REVISION,
        license: "VOICEVOX 音声モデル 利用規約",
        licenses: &[VVM_TERMS, ZUNKO_TERMS, "https://tsumugi-official.studio.site/rule", "https://amehau.com/?page_id=225"],
        notice: "voicevox",
        artifacts: &[Artifact { filename: "0.vvm", size: 59308488, sha256: "ecd35374d4182cd883cba5040376f7f888cc6ba248b1c2f4cea07cdb34bb1318", role: "model", remote: None }],
    },
    release: VVM_RELEASE,
    characters: &[
        Character { speaker_uuid: "7ffcb7ce-00ec-4bdc-82cd-45a8889e43ff", name: "四国めたん", credit: "VOICEVOX:四国めたん", terms: ZUNKO_TERMS, restrictions: &[], styles: &[style(2, "ノーマル"), style(0, "あまあま"), style(6, "ツンツン"), style(4, "セクシー")] },
        Character { speaker_uuid: "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9", name: "ずんだもん", credit: "VOICEVOX:ずんだもん", terms: ZUNKO_TERMS, restrictions: &[], styles: &[style(3, "ノーマル"), style(1, "あまあま"), style(7, "ツンツン"), style(5, "セクシー")] },
        Character {
            speaker_uuid: "35b2c544-660e-401e-b503-0e14c635303a",
            name: "春日部つむぎ",
            credit: "VOICEVOX:春日部つむぎ",
            terms: "https://tsumugi-official.studio.site/rule",
            restrictions: &[],
            styles: &[style(8, "ノーマル")],
        },
        Character {
            speaker_uuid: "3474ee95-c274-47f9-aa1a-8322163d96f1",
            name: "雨晴はう",
            credit: "VOICEVOX:雨晴はう",
            terms: "https://amehau.com/?page_id=225",
            restrictions: &[NO_VOICE_CONVERSION],
            styles: &[style(10, "ノーマル")],
        },
    ],
}];

/// The voice model entry `id`.
pub fn find_pack(id: &str) -> Option<&'static VoicePack> {
    VOICE_PACKS.iter().find(|pack| pack.model.id == id)
}

/// The voice model that holds style `style`, and its character.
pub fn character_of_style(style: u32) -> Option<(&'static VoicePack, &'static Character)> {
    VOICE_PACKS.iter().find_map(|pack| pack.character_of(style).map(|character| (pack, character)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_representative_pack_holds_the_four_characters_of_0_vvm() {
        let pack = find_pack("voicevox-vvm-0").unwrap();
        assert_eq!(pack.characters.iter().map(|c| c.name).collect::<Vec<_>>(), ["四国めたん", "ずんだもん", "春日部つむぎ", "雨晴はう"]);
        assert_eq!(pack.model.artifacts.len(), 1);
        assert_eq!(pack.restrictions(), [NO_VOICE_CONVERSION], "Amehare Hau's terms forbid converted audio");
        assert_eq!(character_of_style(3).map(|(_, c)| c.credit), Some("VOICEVOX:ずんだもん"));
        assert_eq!(character_of_style(10).map(|(_, c)| c.restrictions), Some([NO_VOICE_CONVERSION].as_slice()));
        assert_eq!(character_of_style(9999), None);
    }

    #[test]
    fn styles_credits_and_pages_are_each_characters_own() {
        let mut styles: Vec<u32> = Vec::new();
        for pack in VOICE_PACKS {
            assert_eq!(pack.model.target, VOICEVOX_TARGET);
            assert!(pack.model.licenses.contains(&VVM_TERMS), "{}", pack.model.id);
            for character in pack.characters {
                assert!(character.credit.starts_with("VOICEVOX:"), "{}", character.name);
                assert!(character.terms.starts_with("https://") && pack.model.licenses.contains(&character.terms), "{}", character.name);
                assert!(!character.styles.is_empty());
                assert!(character.restrictions.iter().all(|kind| *kind == NO_VOICE_CONVERSION));
                styles.extend(character.styles.iter().map(|s| s.id));
            }
        }
        let count = styles.len();
        styles.sort_unstable();
        styles.dedup();
        assert_eq!(styles.len(), count, "a style id belongs to one character");
    }
}
