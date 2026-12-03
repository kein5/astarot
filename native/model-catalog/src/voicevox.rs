//! The VOICEVOX voice models the app offers for in-app VOICEVOX (ADR-019): one entry per VVM
//! file, with the characters inside it.
//!
//! A VVM comes from a GitHub release of `VOICEVOX/voicevox_vvm`, not from Hugging Face: the
//! entry's revision is the commit of the release's tag, and [`VoicePack::release`] names the tag
//! the download addresses. The size and SHA-256 are the ones the release publishes. The
//! characters and styles are those of the model's `metas.json`, the file the upstream notes name
//! for telling a VVM apart; the app never reads the models themselves.
//!
//! Each character carries what its own terms ask of the app: the credit to show, the page of its
//! terms and the restrictions the app applies ([`RESTRICTIONS`]). `TERMS.txt` of `voicevox_vvm`
//! (0.16.1 to 0.17.1) has no entry for Amehare Hau (雨晴はう), whose own terms forbid audio that
//! VOICEVOX did not generate directly, so that character carries [`NO_VOICE_CONVERSION`] (decision
//! ★3 (a) of 2026-11-29, Issue #1061). `TERMS.txt` restricts the use of seven characters (No.7,
//! ユーレイちゃん, 青山龍星, もち子さん, 後鬼, Voidoll and ぞん子); the packs that hold them carry those
//! restrictions too, and a user acknowledges each kind before such a pack downloads (Issue #1747).
//! The terms pages were read on 2026-11-29 (the four characters of `0.vvm`) and on 2026-12-03 (the
//! others); they may change without notice, so the app links to them and does not copy them.

use crate::{Artifact, Model};

/// The target of the VOICEVOX voice models.
pub const VOICEVOX_TARGET: &str = "voicevox";
/// A character whose terms forbid passing its voice through voice conversion: speech in that voice
/// does not go into the running conversion.
pub const NO_VOICE_CONVERSION: &str = "no_voice_conversion";
/// A character whose terms let individuals use the voice only for non-commercial purposes, where
/// fan works and income from streaming count as non-commercial; other commercial use needs the
/// rights holder's confirmation first (No.7, ユーレイちゃん).
pub const PERSONAL_NON_COMMERCIAL: &str = "personal_non_commercial";
/// A character whose terms need the rights holder's confirmation first when a company takes part
/// in the use (青山龍星, もち子さん, 後鬼, Voidoll).
pub const COMPANY_USE_NEEDS_PERMISSION: &str = "company_use_needs_permission";
/// A character whose terms need the rights holder's confirmation first for commercial use (ぞん子).
pub const COMMERCIAL_USE_NEEDS_PERMISSION: &str = "commercial_use_needs_permission";
/// A character whose terms leave audio works, voice material and games out of the use they allow
/// (もち子さん).
pub const NO_AUDIO_WORKS: &str = "no_audio_works";
/// Every kind of restriction a character carries, in the order the app lists them. The download
/// review asks for each one with a checkbox of its own, and the UI has words for each.
pub const RESTRICTIONS: [&str; 5] = [NO_VOICE_CONVERSION, PERSONAL_NON_COMMERCIAL, COMPANY_USE_NEEDS_PERMISSION, COMMERCIAL_USE_NEEDS_PERMISSION, NO_AUDIO_WORKS];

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
    /// What the app holds the voice to: kinds of [`RESTRICTIONS`].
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
const TSUMUGI_TERMS: &str = "https://tsumugi-official.studio.site/rule";
const AMEHARE_HAU_TERMS: &str = "https://amehau.com/?page_id=225";
// The pages `TERMS.txt` of the release names, as it writes them.
const NO7_TERMS: &str = "https://voiceseven.com/#j0200";
const GOKI_TERMS: &str = "https://ついなちゃん.com/voicevox_terms/";
const VIRVOX_TERMS: &str = "https://www.virvoxproject.com/voicevoxの利用規約";
const MOCHIKO_TERMS: &str = "https://vtubermochio.wixsite.com/mochizora/利用規約";
const SAYO_TERMS: &str = "https://316soramegu.wixsite.com/sayo-official/guideline";
const VOIDOLL_TERMS: &str = "https://blog.nicovideo.jp/niconews/224589.html";
const ZONKO_TERMS: &str = "https://zonko.zone-energy.jp/guideline";
const URE_CHAN_TERMS: &str = "https://u-stella.co.jp/voicevox-ure-chan-tucumo-terms-of-use/";

const fn style(id: u32, name: &'static str) -> Style {
    Style { id, name }
}

/// The entry of one voice model of the release: the terms of the release first, then the pages of
/// its characters' own terms, each once, in the order of its characters.
const fn vvm_model(id: &'static str, name: &'static str, licenses: &'static [&'static str], artifacts: &'static [Artifact]) -> Model {
    Model { id, target: VOICEVOX_TARGET, name, provider: "VOICEVOX", repo: VVM_REPO, revision: VVM_REVISION, license: "VOICEVOX 音声モデル 利用規約", licenses, notice: "voicevox", artifacts }
}

/// The file of a voice model, with the size and SHA-256 its release publishes.
const fn vvm(filename: &'static str, size: u64, sha256: &'static str) -> Artifact {
    Artifact { filename, size, sha256, role: "model", remote: None }
}

// A character in two packs: the same id, credit, terms and restrictions in each, with the styles
// of that pack.
const ZUNDAMON: Character =
    Character { speaker_uuid: "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9", name: "ずんだもん", credit: "VOICEVOX:ずんだもん", terms: ZUNKO_TERMS, restrictions: &[], styles: &[] };
const GOKI: Character =
    Character { speaker_uuid: "0f56c2f2-644c-49c9-8989-94e11f7129d0", name: "後鬼", credit: "VOICEVOX:後鬼", terms: GOKI_TERMS, restrictions: &[COMPANY_USE_NEEDS_PERMISSION], styles: &[] };

/// The voice models offered, in the order of their files. The first is the representative pack
/// under the standard terms (decision ★3 (a) of 2026-11-23): 0.vvm, with four characters. The
/// others are the packs that hold a character whose terms restrict its use (Issue #1747); none of
/// them is a default or a recommendation.
pub const VOICE_PACKS: &[VoicePack] = &[
    VoicePack {
        model: vvm_model(
            "voicevox-vvm-0",
            "VOICEVOX 0.vvm",
            &[VVM_TERMS, ZUNKO_TERMS, TSUMUGI_TERMS, AMEHARE_HAU_TERMS],
            &[vvm("0.vvm", 59308488, "ecd35374d4182cd883cba5040376f7f888cc6ba248b1c2f4cea07cdb34bb1318")],
        ),
        release: VVM_RELEASE,
        characters: &[
            Character {
                speaker_uuid: "7ffcb7ce-00ec-4bdc-82cd-45a8889e43ff",
                name: "四国めたん",
                credit: "VOICEVOX:四国めたん",
                terms: ZUNKO_TERMS,
                restrictions: &[],
                styles: &[style(2, "ノーマル"), style(0, "あまあま"), style(6, "ツンツン"), style(4, "セクシー")],
            },
            Character { styles: &[style(3, "ノーマル"), style(1, "あまあま"), style(7, "ツンツン"), style(5, "セクシー")], ..ZUNDAMON },
            Character {
                speaker_uuid: "35b2c544-660e-401e-b503-0e14c635303a",
                name: "春日部つむぎ",
                credit: "VOICEVOX:春日部つむぎ",
                terms: TSUMUGI_TERMS,
                restrictions: &[],
                styles: &[style(8, "ノーマル")],
            },
            Character {
                speaker_uuid: "3474ee95-c274-47f9-aa1a-8322163d96f1",
                name: "雨晴はう",
                credit: "VOICEVOX:雨晴はう",
                terms: AMEHARE_HAU_TERMS,
                restrictions: &[NO_VOICE_CONVERSION],
                styles: &[style(10, "ノーマル")],
            },
        ],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-6", "VOICEVOX 6.vvm", &[VVM_TERMS, NO7_TERMS], &[vvm("6.vvm", 59304854, "975d29f225cf605b0e75a0bb66f3f952821b16bbfa49a3a9b96a7688bf21abbe")]),
        release: VVM_RELEASE,
        characters: &[Character {
            speaker_uuid: "044830d2-f23b-44d6-ac0d-b5d733caa900",
            name: "No.7",
            credit: "VOICEVOX:No.7",
            terms: NO7_TERMS,
            restrictions: &[PERSONAL_NON_COMMERCIAL],
            styles: &[style(29, "ノーマル"), style(30, "アナウンス"), style(31, "読み聞かせ")],
        }],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-7", "VOICEVOX 7.vvm", &[VVM_TERMS, GOKI_TERMS], &[vvm("7.vvm", 58326212, "d8e3bc97610805901fb7647226a233fe15056f30d1f91d270895c60198625569")]),
        release: VVM_RELEASE,
        characters: &[Character { styles: &[style(27, "人間ver."), style(28, "ぬいぐるみver.")], ..GOKI }],
    },
    VoicePack {
        model: vvm_model(
            "voicevox-vvm-15",
            "VOICEVOX 15.vvm",
            &[VVM_TERMS, ZUNKO_TERMS, VIRVOX_TERMS, MOCHIKO_TERMS, SAYO_TERMS],
            &[vvm("15.vvm", 67265793, "c29b0c0f8e332fcedc2a5de4b4426feb75fc9f587c314da99af8dbc964287221")],
        ),
        release: VVM_RELEASE,
        characters: &[
            Character { styles: &[style(75, "ヘロヘロ"), style(76, "なみだめ")], ..ZUNDAMON },
            Character {
                speaker_uuid: "4f51116a-d9ee-4516-925d-21f183e2afad",
                name: "青山龍星",
                credit: "VOICEVOX:青山龍星",
                terms: VIRVOX_TERMS,
                restrictions: &[COMPANY_USE_NEEDS_PERMISSION],
                styles: &[style(13, "ノーマル"), style(81, "熱血"), style(82, "不機嫌"), style(83, "喜び"), style(84, "しっとり"), style(85, "かなしみ"), style(86, "囁き")],
            },
            Character {
                speaker_uuid: "9f3ee141-26ad-437e-97bd-d22298d02ad2",
                name: "もち子さん",
                credit: "VOICEVOX:もち子(cv 明日葉よもぎ)",
                terms: MOCHIKO_TERMS,
                restrictions: &[COMPANY_USE_NEEDS_PERMISSION, NO_AUDIO_WORKS],
                styles: &[style(20, "ノーマル"), style(66, "セクシー／あん子"), style(77, "泣き"), style(78, "怒り"), style(79, "喜び"), style(80, "のんびり")],
            },
            Character {
                speaker_uuid: "a8cc6d22-aad0-4ab8-bf1e-2f843924164a", name: "小夜/SAYO", credit: "VOICEVOX:小夜/SAYO", terms: SAYO_TERMS, restrictions: &[], styles: &[style(46, "ノーマル")]
            },
        ],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-16", "VOICEVOX 16.vvm", &[VVM_TERMS, GOKI_TERMS], &[vvm("16.vvm", 59303880, "545a2365dbb3f457d2ee9e24b45313968aa4c8351d513f3a79d9922a17569cab")]),
        release: VVM_RELEASE,
        characters: &[Character { styles: &[style(87, "人間（怒り）ver."), style(88, "鬼ver.")], ..GOKI }],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-17", "VOICEVOX 17.vvm", &[VVM_TERMS, VOIDOLL_TERMS], &[vvm("17.vvm", 59304258, "eb96b6c71fa80f905a86ec7f221f10fbf31f84c0675f919a25d198d8561e3f9a")]),
        release: VVM_RELEASE,
        characters: &[Character {
            speaker_uuid: "0ebe2c7d-96f3-4f0e-a2e3-ae13fe27c403",
            name: "Voidoll",
            credit: "VOICEVOX:Voidoll(CV:丹下桜)",
            terms: VOIDOLL_TERMS,
            restrictions: &[COMPANY_USE_NEEDS_PERMISSION],
            styles: &[style(89, "ノーマル")],
        }],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-18", "VOICEVOX 18.vvm", &[VVM_TERMS, ZONKO_TERMS, ZUNKO_TERMS], &[vvm("18.vvm", 62519486, "33e5177ebbe1ec5829769c1017f1294641dbf22c43cd2af4896ae0738a14ed13")]),
        release: VVM_RELEASE,
        characters: &[
            Character {
                speaker_uuid: "0156da66-4300-474a-a398-49eb2e8dd853",
                name: "ぞん子",
                credit: "VOICEVOX:ぞん子",
                terms: ZONKO_TERMS,
                restrictions: &[COMMERCIAL_USE_NEEDS_PERMISSION],
                styles: &[style(90, "ノーマル"), style(91, "低血圧"), style(92, "覚醒"), style(93, "実況風")],
            },
            Character {
                speaker_uuid: "4614a7de-9829-465d-9791-97eb8a5f9b86",
                name: "中部つるぎ",
                credit: "VOICEVOX:中部つるぎ",
                terms: ZUNKO_TERMS,
                restrictions: &[],
                styles: &[style(94, "ノーマル"), style(95, "怒り"), style(96, "ヒソヒソ"), style(97, "おどおど"), style(98, "絶望と敗北")],
            },
        ],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-20", "VOICEVOX 20.vvm", &[VVM_TERMS, URE_CHAN_TERMS], &[vvm("20.vvm", 60535324, "fcfa6438d71df86c2013a8f285224fb96b632c4f07486d9855474f3df9a50a09")]),
        release: VVM_RELEASE,
        characters: &[Character {
            speaker_uuid: "462cd6b4-c088-42b0-b357-3816e24f112e",
            name: "ユーレイちゃん",
            credit: "VOICEVOX:ユーレイちゃん(CV:神崎零)",
            terms: URE_CHAN_TERMS,
            restrictions: &[PERSONAL_NON_COMMERCIAL],
            styles: &[style(102, "ノーマル"), style(103, "甘々"), style(104, "哀しみ"), style(105, "ささやき"), style(106, "ツクモちゃん")],
        }],
    },
];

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

    fn names(pack: &VoicePack) -> Vec<&'static str> {
        pack.characters.iter().map(|c| c.name).collect()
    }

    #[test]
    fn the_representative_pack_holds_the_four_characters_of_0_vvm() {
        let pack = find_pack("voicevox-vvm-0").unwrap();
        assert_eq!(names(pack), ["四国めたん", "ずんだもん", "春日部つむぎ", "雨晴はう"]);
        assert_eq!(pack.model.artifacts.len(), 1);
        assert_eq!(pack.restrictions(), [NO_VOICE_CONVERSION], "Amehare Hau's terms forbid converted audio");
        assert_eq!(character_of_style(3).map(|(_, c)| c.credit), Some("VOICEVOX:ずんだもん"));
        assert_eq!(character_of_style(10).map(|(_, c)| c.restrictions), Some([NO_VOICE_CONVERSION].as_slice()));
        assert_eq!(character_of_style(9999), None);
    }

    // TERMS.txt of the release restricts seven characters; their packs are 6, 7, 15, 16, 17, 18
    // and 20.vvm. Each pack carries the kinds of its characters, and 15.vvm and 18.vvm also hold
    // characters under the standard terms.
    #[test]
    fn the_packs_of_the_restricted_characters_carry_their_restrictions() {
        let packs: Vec<(&str, Vec<&str>, Vec<&str>)> = VOICE_PACKS.iter().map(|pack| (pack.model.id, names(pack), pack.restrictions())).collect();
        assert_eq!(
            packs,
            [
                ("voicevox-vvm-0", vec!["四国めたん", "ずんだもん", "春日部つむぎ", "雨晴はう"], vec![NO_VOICE_CONVERSION]),
                ("voicevox-vvm-6", vec!["No.7"], vec![PERSONAL_NON_COMMERCIAL]),
                ("voicevox-vvm-7", vec!["後鬼"], vec![COMPANY_USE_NEEDS_PERMISSION]),
                ("voicevox-vvm-15", vec!["ずんだもん", "青山龍星", "もち子さん", "小夜/SAYO"], vec![COMPANY_USE_NEEDS_PERMISSION, NO_AUDIO_WORKS]),
                ("voicevox-vvm-16", vec!["後鬼"], vec![COMPANY_USE_NEEDS_PERMISSION]),
                ("voicevox-vvm-17", vec!["Voidoll"], vec![COMPANY_USE_NEEDS_PERMISSION]),
                ("voicevox-vvm-18", vec!["ぞん子", "中部つるぎ"], vec![COMMERCIAL_USE_NEEDS_PERMISSION]),
                ("voicevox-vvm-20", vec!["ユーレイちゃん"], vec![PERSONAL_NON_COMMERCIAL]),
            ]
        );
        let restricted: Vec<(&str, &[&str])> = VOICE_PACKS.iter().flat_map(|pack| pack.characters).filter(|c| !c.restrictions.is_empty()).map(|c| (c.name, c.restrictions)).collect();
        assert!(restricted.contains(&("もち子さん", &[COMPANY_USE_NEEDS_PERMISSION, NO_AUDIO_WORKS][..])));
        // The credits that differ from the name, as TERMS.txt writes them.
        let credit = |style| character_of_style(style).map(|(_, c)| c.credit);
        assert_eq!([credit(20), credit(89), credit(102)], [Some("VOICEVOX:もち子(cv 明日葉よもぎ)"), Some("VOICEVOX:Voidoll(CV:丹下桜)"), Some("VOICEVOX:ユーレイちゃん(CV:神崎零)")]);
        // A standard character in a pack with restrictions carries none of them.
        assert_eq!(character_of_style(46).map(|(pack, c)| (pack.model.id, c.restrictions)), Some(("voicevox-vvm-15", &[][..])));
        assert_eq!(character_of_style(94).map(|(_, c)| c.restrictions), Some(&[][..]));
    }

    #[test]
    fn styles_credits_and_pages_are_each_characters_own() {
        let mut styles: Vec<u32> = Vec::new();
        for pack in VOICE_PACKS {
            assert_eq!(pack.model.target, VOICEVOX_TARGET);
            assert_eq!(pack.model.name, format!("VOICEVOX {}", pack.model.artifacts[0].filename));
            assert_eq!(pack.model.id, format!("voicevox-vvm-{}", pack.model.artifacts[0].filename.trim_end_matches(".vvm")));
            // The release's terms, then each character's page once, in the order of the characters.
            let mut pages = vec![VVM_TERMS];
            for character in pack.characters {
                if !pages.contains(&character.terms) {
                    pages.push(character.terms);
                }
            }
            assert_eq!(pack.model.licenses, pages.as_slice(), "{}", pack.model.id);
            for character in pack.characters {
                assert!(character.credit.starts_with("VOICEVOX:"), "{}", character.name);
                assert!(character.terms.starts_with("https://"), "{}", character.name);
                assert!(!character.styles.is_empty());
                assert!(character.restrictions.iter().all(|kind| RESTRICTIONS.contains(kind)), "{}", character.name);
                styles.extend(character.styles.iter().map(|s| s.id));
            }
        }
        let count = styles.len();
        styles.sort_unstable();
        styles.dedup();
        assert_eq!(styles.len(), count, "a style id belongs to one character");
    }

    // A character split over two packs is the same character in each, with other styles.
    #[test]
    fn a_character_in_two_packs_is_the_same_in_each() {
        for (uuid, packs) in [("388f246b-8c41-4ac1-8e2d-5d79f3ff56d9", ["voicevox-vvm-0", "voicevox-vvm-15"]), ("0f56c2f2-644c-49c9-8989-94e11f7129d0", ["voicevox-vvm-7", "voicevox-vvm-16"])] {
            let found: Vec<Character> = packs.iter().map(|id| *find_pack(id).unwrap().characters.iter().find(|c| c.speaker_uuid == uuid).unwrap()).map(|c| Character { styles: &[], ..c }).collect();
            assert_eq!(found[0], found[1], "{uuid}");
        }
        let in_packs = |uuid: &str| VOICE_PACKS.iter().filter(|pack| pack.characters.iter().any(|c| c.speaker_uuid == uuid)).count();
        assert_eq!(VOICE_PACKS.iter().flat_map(|pack| pack.characters).filter(|c| in_packs(c.speaker_uuid) > 1).count(), 4);
    }
}
