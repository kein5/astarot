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
//! ★3 (a) of 2026-11-29, Issue #1061). So does ナースロボ＿タイプＴ, whose own terms forbid turning
//! its audio into another voice with an AI voice changer. `TERMS.txt` restricts the use of seven characters (No.7,
//! ユーレイちゃん, 青山龍星, もち子さん, 後鬼, Voidoll and ぞん子); the packs that hold them carry those
//! restrictions too, and a user acknowledges each kind before such a pack downloads (Issue #1747).
//! The terms pages were read on 2026-11-29 (the four characters of `0.vvm`) and on 2026-12-03 (the
//! others; WhiteCUL's site shows another page now, so its terms were read in a copy of 2025-01-16
//! on the Internet Archive, and the page of 琴詠ニア could not be read); they may change without
//! notice, so the app links to them and does not copy them.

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

// The pages of the characters' own terms, as TERMS.txt of the release names them. Amehare Hau has
// no entry there; her page is the one the VOICEVOX site links. 波音リツ's page in TERMS.txt says its
// terms moved to RITSU_TERMS, and 離途's site serves its terms at RITO_TERMS.
const ZUNKO_TERMS: &str = "https://zunko.jp/con_ongen_kiyaku.html";
const TSUMUGI_TERMS: &str = "https://tsumugi-official.studio.site/rule";
const AMEHARE_HAU_TERMS: &str = "https://amehau.com/?page_id=225";
const NO7_TERMS: &str = "https://voiceseven.com/#j0200";
const GOKI_TERMS: &str = "https://ついなちゃん.com/voicevox_terms/";
// The VirVox Project's site is down for maintenance (checked on 2026-12-23, first seen on
// 2026-12-03): the link is its page's copy of 2026-10-08 on the Internet Archive. When the site is
// back, compare the page with the copy and link https://www.virvoxproject.com/voicevoxの利用規約 again.
const VIRVOX_TERMS: &str = "https://web.archive.org/web/20261008172306/https://www.virvoxproject.com/voicevoxの利用規約";
const MOCHIKO_TERMS: &str = "https://vtubermochio.wixsite.com/mochizora/利用規約";
const SAYO_TERMS: &str = "https://316soramegu.wixsite.com/sayo-official/guideline";
const VOIDOLL_TERMS: &str = "https://blog.nicovideo.jp/niconews/224589.html";
const ZONKO_TERMS: &str = "https://zonko.zone-energy.jp/guideline";
const URE_CHAN_TERMS: &str = "https://u-stella.co.jp/voicevox-ure-chan-tucumo-terms-of-use/";
const HIMARI_TERMS: &str = "https://meimeihimari.wixsite.com/himari/terms-of-use";
const RITSU_TERMS: &str = "https://www.canon-voice.com/terms/";
const KENZAKI_TERMS: &str = "https://frontier.creatia.cc/fanclubs/413/posts/4507";
// WhiteCUL's site no longer serves the page TERMS.txt names (https://www.whitecul.com/guideline):
// the link is its copy of 2025-01-16 on the Internet Archive, which the UI says is a copy.
const WHITECUL_TERMS: &str = "https://web.archive.org/web/20250116120251/https://www.whitecul.com/guideline";
const CHIBI_JII_TERMS: &str = "https://docs.google.com/presentation/d/1AcD8zXkfzKFf2ertHwWRwJuQXjNnijMxhz7AJzEkaI4";
const MIKO_TERMS: &str = "https://voicevox35miko.studio.site/rule";
const NURSE_ROBO_TERMS: &str = "https://www.krnr.top/rules";
const BENIZAKURA_TERMS: &str = "https://commons.nicovideo.jp/material/nc296132";
const NANA_TERMS: &str = "https://nanahira.jp/haruka_nana/guideline.html";
const NEKOTSUKA_TERMS: &str = "https://nekotukarb.wixsite.com/nekonohako/利用規約";
const MARON_TERMS: &str = "https://aivoice.jp/character/maron/";
const ILTAN_TERMS: &str = "https://www.infiniteloop.co.jp/special/iltan/terms/";
const HANAMARU_TERMS: &str = "https://100hanamaru.wixsite.com/manbetsu-hanamaru/rule";
const NIA_TERMS: &str = "https://commons.nicovideo.jp/works/nc315435";
const RITO_TERMS: &str = "https://litmus9.com/voicebank";
const TOBARI_TERMS: &str = "https://yogataritobari.studio.site/#rules";
const YUKA_TERMS: &str = "https://satoishiyuka.wixsite.com/satoishi/kiyaku";
const COBACO_TERMS: &str = "https://vv-cobaco.com/terms";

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

// A character in two or three packs: the same id, credit, terms and restrictions in each, with
// the styles of that pack.
const SHIKOKU_METAN: Character =
    Character { speaker_uuid: "7ffcb7ce-00ec-4bdc-82cd-45a8889e43ff", name: "四国めたん", credit: "VOICEVOX:四国めたん", terms: ZUNKO_TERMS, restrictions: &[], styles: &[] };
const ZUNDAMON: Character =
    Character { speaker_uuid: "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9", name: "ずんだもん", credit: "VOICEVOX:ずんだもん", terms: ZUNKO_TERMS, restrictions: &[], styles: &[] };
const KYUSHU_SORA: Character =
    Character { speaker_uuid: "481fb609-6446-4870-9f46-90c4dd623403", name: "九州そら", credit: "VOICEVOX:九州そら", terms: ZUNKO_TERMS, restrictions: &[], styles: &[] };
const KURONO_TAKEHIRO: Character =
    Character { speaker_uuid: "c30dc15a-0992-4f8d-8bb8-ad3b314e6a6f", name: "玄野武宏", credit: "VOICEVOX:玄野武宏", terms: VIRVOX_TERMS, restrictions: &[], styles: &[] };
const GOKI: Character =
    Character { speaker_uuid: "0f56c2f2-644c-49c9-8989-94e11f7129d0", name: "後鬼", credit: "VOICEVOX:後鬼", terms: GOKI_TERMS, restrictions: &[COMPANY_USE_NEEDS_PERMISSION], styles: &[] };
const NEKOTSUKA_AL: Character =
    Character { speaker_uuid: "00a5c10c-d3bd-459f-83fd-43180b521a44", name: "猫使アル", credit: "VOICEVOX:猫使アル", terms: NEKOTSUKA_TERMS, restrictions: &[], styles: &[] };
const NEKOTSUKA_BI: Character =
    Character { speaker_uuid: "c20a2254-0349-4470-9fc8-e5c0f8cf3404", name: "猫使ビィ", credit: "VOICEVOX:猫使ビィ", terms: NEKOTSUKA_TERMS, restrictions: &[], styles: &[] };
const ANKOMON: Character =
    Character { speaker_uuid: "3be49e15-34bb-48a0-9e2f-9b80c96e9905", name: "あんこもん", credit: "VOICEVOX:あんこもん", terms: ZUNKO_TERMS, restrictions: &[], styles: &[] };

/// The voice models offered: the talk models of the release, `0.vvm` to `25.vvm`, in the order of
/// their files. The first is the representative pack (decision ★3 (a) of 2026-11-23): 0.vvm, with
/// four characters. Seven hold a character whose terms restrict its use (Issue #1747): 6, 7, 15,
/// 16, 17, 18 and 20.vvm. The other eighteen hold only characters under the standard terms of
/// TERMS.txt (decision ★1 (a) of PR #1778, 2026-12-03). None of them is a default or a
/// recommendation. VOICEVOX Nemo (`n0.vvm`) and the singing voices (`s0.vvm`) are not offered.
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
            Character { styles: &[style(2, "ノーマル"), style(0, "あまあま"), style(6, "ツンツン"), style(4, "セクシー")], ..SHIKOKU_METAN },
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
        model: vvm_model("voicevox-vvm-1", "VOICEVOX 1.vvm", &[VVM_TERMS, HIMARI_TERMS], &[vvm("1.vvm", 60571189, "e16ffb6fc3e13e1be4ebc3831cc39df019cbac96b28bbed7653a4bb51c4d7d5d")]),
        release: VVM_RELEASE,
        characters: &[Character {
            speaker_uuid: "8eaad775-3119-417e-8cf4-2a10bfd592c8",
            name: "冥鳴ひまり",
            credit: "VOICEVOX:冥鳴ひまり",
            terms: HIMARI_TERMS,
            restrictions: &[],
            styles: &[style(14, "ノーマル")],
        }],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-2", "VOICEVOX 2.vvm", &[VVM_TERMS, ZUNKO_TERMS], &[vvm("2.vvm", 59308683, "2eb9a67e3bce09a7f209eb21a56926fa94476352b6ce874c9acd8f465871a4f4")]),
        release: VVM_RELEASE,
        characters: &[Character { styles: &[style(16, "ノーマル"), style(15, "あまあま"), style(18, "ツンツン"), style(17, "セクシー")], ..KYUSHU_SORA }],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-3", "VOICEVOX 3.vvm", &[VVM_TERMS, RITSU_TERMS, ZUNKO_TERMS], &[vvm("3.vvm", 63346737, "54aeea4aa51c56e87acc1d406fafc2bd980414c36ebceae0830340b83791d3d7")]),
        release: VVM_RELEASE,
        characters: &[
            Character {
                speaker_uuid: "b1a81618-b27b-40d2-b0ea-27a9ad408c4b",
                name: "波音リツ",
                credit: "VOICEVOX:波音リツ",
                terms: RITSU_TERMS,
                restrictions: &[],
                styles: &[style(9, "ノーマル"), style(65, "クイーン")],
            },
            Character {
                speaker_uuid: "1f18ffc3-47ea-4ce0-9829-0576d03a7ec8",
                name: "中国うさぎ",
                credit: "VOICEVOX:中国うさぎ",
                terms: ZUNKO_TERMS,
                restrictions: &[],
                styles: &[style(61, "ノーマル"), style(62, "おどろき"), style(63, "こわがり"), style(64, "へろへろ")],
            },
        ],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-4", "VOICEVOX 4.vvm", &[VVM_TERMS, VIRVOX_TERMS, KENZAKI_TERMS], &[vvm("4.vvm", 59304904, "716d2900f6b93ba22119af0e236c32fdbf6fea81c519b5d4830afcb2db349522")]),
        release: VVM_RELEASE,
        characters: &[
            Character { styles: &[style(11, "ノーマル")], ..KURONO_TAKEHIRO },
            Character {
                speaker_uuid: "1a17ca16-7ee5-4ea5-b191-2f02ace24d21",
                name: "剣崎雌雄",
                credit: "VOICEVOX:剣崎雌雄",
                terms: KENZAKI_TERMS,
                restrictions: &[],
                styles: &[style(21, "ノーマル")],
            },
        ],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-5", "VOICEVOX 5.vvm", &[VVM_TERMS, ZUNKO_TERMS], &[vvm("5.vvm", 57611312, "67451cdbc3e473dba4d09c878903a656be9e7030cb5901155e5a51634ed8b318")]),
        release: VVM_RELEASE,
        characters: &[
            Character { styles: &[style(36, "ささやき"), style(37, "ヒソヒソ")], ..SHIKOKU_METAN },
            Character { styles: &[style(22, "ささやき"), style(38, "ヒソヒソ")], ..ZUNDAMON },
            Character { styles: &[style(19, "ささやき")], ..KYUSHU_SORA },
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
        model: vvm_model("voicevox-vvm-8", "VOICEVOX 8.vvm", &[VVM_TERMS, WHITECUL_TERMS], &[vvm("8.vvm", 59304782, "0625c497f1f22be87d03281676c0292d834e262338e70ccaf83af7f34aa83b99")]),
        release: VVM_RELEASE,
        characters: &[Character {
            speaker_uuid: "67d5d8da-acd7-4207-bb10-b5542d3a663b",
            name: "WhiteCUL",
            credit: "VOICEVOX:WhiteCUL",
            terms: WHITECUL_TERMS,
            restrictions: &[],
            styles: &[style(23, "ノーマル"), style(24, "たのしい"), style(25, "かなしい"), style(26, "びえーん")],
        }],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-9", "VOICEVOX 9.vvm", &[VVM_TERMS, VIRVOX_TERMS], &[vvm("9.vvm", 58328935, "3dca586c0aa553772419bdc090045f9ea73bd9ed82b88b7dd5737bdd6eddee29")]),
        release: VVM_RELEASE,
        characters: &[Character {
            speaker_uuid: "e5020595-5c5d-4e87-b849-270a518d0dcf",
            name: "白上虎太郎",
            credit: "VOICEVOX:白上虎太郎",
            terms: VIRVOX_TERMS,
            restrictions: &[],
            styles: &[style(12, "ふつう"), style(32, "わーい"), style(33, "びくびく"), style(34, "おこ"), style(35, "びえーん")],
        }],
    },
    VoicePack {
        model: vvm_model(
            "voicevox-vvm-10",
            "VOICEVOX 10.vvm",
            &[VVM_TERMS, VIRVOX_TERMS, CHIBI_JII_TERMS],
            &[vvm("10.vvm", 58327087, "dea2104b05391fdc37d8c27b4104569d5bff3a52bcb9e4077bb2b1f951c7524a")],
        ),
        release: VVM_RELEASE,
        characters: &[
            Character { styles: &[style(39, "喜び"), style(40, "ツンギレ"), style(41, "悲しみ")], ..KURONO_TAKEHIRO },
            Character {
                speaker_uuid: "468b8e94-9da4-4f7a-8715-a22a48844f9e",
                name: "ちび式じい",
                credit: "VOICEVOX:ちび式じい",
                terms: CHIBI_JII_TERMS,
                restrictions: &[],
                styles: &[style(42, "ノーマル")],
            },
        ],
    },
    VoicePack {
        model: vvm_model(
            "voicevox-vvm-11",
            "VOICEVOX 11.vvm",
            &[VVM_TERMS, MIKO_TERMS, NURSE_ROBO_TERMS],
            &[vvm("11.vvm", 61687324, "3fb0c0f12ec37fda568020509d6e63a0a6b5d6edf3c2330508c6bf4e3eeb8b82")],
        ),
        release: VVM_RELEASE,
        characters: &[
            Character {
                speaker_uuid: "0693554c-338e-4790-8982-b9c6d476dc69",
                name: "櫻歌ミコ",
                credit: "VOICEVOX:櫻歌ミコ",
                terms: MIKO_TERMS,
                restrictions: &[],
                styles: &[style(43, "ノーマル"), style(44, "第二形態"), style(45, "ロリ")],
            },
            Character {
                speaker_uuid: "882a636f-3bac-431a-966d-c5e6bba9f949",
                name: "ナースロボ＿タイプＴ",
                credit: "VOICEVOX:ナースロボ＿タイプＴ",
                terms: NURSE_ROBO_TERMS,
                restrictions: &[NO_VOICE_CONVERSION],
                styles: &[style(47, "ノーマル"), style(48, "楽々"), style(49, "恐怖"), style(50, "内緒話")],
            },
        ],
    },
    VoicePack {
        model: vvm_model(
            "voicevox-vvm-12",
            "VOICEVOX 12.vvm",
            &[VVM_TERMS, BENIZAKURA_TERMS, VIRVOX_TERMS],
            &[vvm("12.vvm", 59305189, "894464a6cbf59bdf930b8406097f44d2f25bb762db5bc71c9e9c31e1f904c715")],
        ),
        release: VVM_RELEASE,
        characters: &[
            Character {
                speaker_uuid: "471e39d2-fb11-4c8c-8d89-4b322d2498e0",
                name: "†聖騎士 紅桜†",
                credit: "VOICEVOX:†聖騎士 紅桜†",
                terms: BENIZAKURA_TERMS,
                restrictions: &[],
                styles: &[style(51, "ノーマル")],
            },
            Character {
                speaker_uuid: "0acebdee-a4a5-4e12-a695-e19609728e30", name: "雀松朱司", credit: "VOICEVOX:雀松朱司", terms: VIRVOX_TERMS, restrictions: &[], styles: &[style(52, "ノーマル")]
            },
            Character {
                speaker_uuid: "7d1e7ba7-f957-40e5-a3fc-da49f769ab65",
                name: "麒ヶ島宗麟",
                credit: "VOICEVOX:麒ヶ島宗麟",
                terms: VIRVOX_TERMS,
                restrictions: &[],
                styles: &[style(53, "ノーマル")],
            },
        ],
    },
    VoicePack {
        model: vvm_model(
            "voicevox-vvm-13",
            "VOICEVOX 13.vvm",
            &[VVM_TERMS, NANA_TERMS, NEKOTSUKA_TERMS],
            &[vvm("13.vvm", 61686018, "df381d94df92992c4170017d2f1ca386f7a5c3cb559e1bd0578f899910529e29")],
        ),
        release: VVM_RELEASE,
        characters: &[
            Character {
                speaker_uuid: "ba5d2428-f7e0-4c20-ac41-9dd56e9178b4", name: "春歌ナナ", credit: "VOICEVOX:春歌ナナ", terms: NANA_TERMS, restrictions: &[], styles: &[style(54, "ノーマル")]
            },
            Character { styles: &[style(55, "ノーマル"), style(56, "おちつき"), style(57, "うきうき")], ..NEKOTSUKA_AL },
            Character { styles: &[style(58, "ノーマル"), style(59, "おちつき"), style(60, "人見知り")], ..NEKOTSUKA_BI },
        ],
    },
    VoicePack {
        model: vvm_model(
            "voicevox-vvm-14",
            "VOICEVOX 14.vvm",
            &[VVM_TERMS, MARON_TERMS, ILTAN_TERMS, HANAMARU_TERMS, NIA_TERMS],
            &[vvm("14.vvm", 66281498, "63cbabeb29ee9a4837a2462c77fc5cecd380abb5bdbcda4c40b3c34f8f2f9d38")],
        ),
        release: VVM_RELEASE,
        characters: &[
            Character {
                speaker_uuid: "04dbd989-32d0-40b4-9e71-17c920f2a8a9",
                name: "栗田まろん",
                credit: "VOICEVOX:栗田まろん",
                terms: MARON_TERMS,
                restrictions: &[],
                styles: &[style(67, "ノーマル")],
            },
            Character {
                speaker_uuid: "dda44ade-5f9c-4a3a-9d2c-2a976c7476d9",
                name: "あいえるたん",
                credit: "VOICEVOX:あいえるたん",
                terms: ILTAN_TERMS,
                restrictions: &[],
                styles: &[style(68, "ノーマル")],
            },
            Character {
                speaker_uuid: "287aa49f-e56b-4530-a469-855776c84a8d",
                name: "満別花丸",
                credit: "VOICEVOX:満別花丸",
                terms: HANAMARU_TERMS,
                restrictions: &[],
                styles: &[style(69, "ノーマル"), style(70, "元気"), style(71, "ささやき"), style(72, "ぶりっ子"), style(73, "ボーイ")],
            },
            Character {
                speaker_uuid: "97a4af4b-086e-4efd-b125-7ae2da85e697", name: "琴詠ニア", credit: "VOICEVOX:琴詠ニア", terms: NIA_TERMS, restrictions: &[], styles: &[style(74, "ノーマル")]
            },
        ],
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
        model: vvm_model("voicevox-vvm-19", "VOICEVOX 19.vvm", &[VVM_TERMS, RITO_TERMS, VIRVOX_TERMS], &[vvm("19.vvm", 60021787, "b9e1c5ddd5b418a6f1d6377d7d00df32c682b580ac9d326675ba4e0b7bb4fc3d")]),
        release: VVM_RELEASE,
        characters: &[
            Character {
                speaker_uuid: "3b91e034-e028-4acb-a08d-fbdcd207ea63",
                name: "離途",
                credit: "VOICEVOX:離途",
                terms: RITO_TERMS,
                restrictions: &[],
                styles: &[style(99, "ノーマル"), style(101, "シリアス")],
            },
            Character {
                speaker_uuid: "0b466290-f9b6-4718-8d37-6c0c81e824ac",
                name: "黒沢冴白",
                credit: "VOICEVOX:黒沢冴白",
                terms: VIRVOX_TERMS,
                restrictions: &[],
                styles: &[style(100, "ノーマル")],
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
    VoicePack {
        model: vvm_model(
            "voicevox-vvm-21",
            "VOICEVOX 21.vvm",
            &[VVM_TERMS, NEKOTSUKA_TERMS, ZUNKO_TERMS],
            &[vvm("21.vvm", 63195138, "f6b937e953409a65f3d7609335a4dfd19fdd9458be27d988bdd8296034adfaf6")],
        ),
        release: VVM_RELEASE,
        characters: &[
            Character { styles: &[style(110, "つよつよ"), style(111, "へろへろ")], ..NEKOTSUKA_AL },
            Character { styles: &[style(112, "つよつよ")], ..NEKOTSUKA_BI },
            Character {
                speaker_uuid: "80802b2d-8c75-4429-978b-515105017010",
                name: "東北ずん子",
                credit: "VOICEVOX:東北ずん子",
                terms: ZUNKO_TERMS,
                restrictions: &[],
                styles: &[style(107, "ノーマル")],
            },
            Character {
                speaker_uuid: "1bd6b32b-d650-4072-bbe5-1d0ef4aaa28b",
                name: "東北きりたん",
                credit: "VOICEVOX:東北きりたん",
                terms: ZUNKO_TERMS,
                restrictions: &[],
                styles: &[style(108, "ノーマル")],
            },
            Character {
                speaker_uuid: "ab4c31a3-8769-422a-b412-708f5ae637e8",
                name: "東北イタコ",
                credit: "VOICEVOX:東北イタコ",
                terms: ZUNKO_TERMS,
                restrictions: &[],
                styles: &[style(109, "ノーマル")],
            },
        ],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-22", "VOICEVOX 22.vvm", &[VVM_TERMS, ZUNKO_TERMS], &[vvm("22.vvm", 63409684, "1c580f93caaa89f517d2431ee82519eab39c389d1bfb8791035f5c5af71eb17d")]),
        release: VVM_RELEASE,
        characters: &[Character { styles: &[style(113, "ノーマル"), style(114, "つよつよ"), style(115, "よわよわ"), style(116, "けだるげ")], ..ANKOMON }],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-23", "VOICEVOX 23.vvm", &[VVM_TERMS, ZUNKO_TERMS], &[vvm("23.vvm", 60022581, "4e09d14a73e5c3e6ec237cf37aae1ce44464e0d4b8a36e7580cb7b475f494dda")]),
        release: VVM_RELEASE,
        characters: &[Character { styles: &[style(117, "ささやき")], ..ANKOMON }],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-24", "VOICEVOX 24.vvm", &[VVM_TERMS, TOBARI_TERMS, YUKA_TERMS], &[vvm("24.vvm", 60024319, "3e62f5ce0ac345ed74c0e3bc9051cd99baaed37389e33f64195c9e0e49f34594")]),
        release: VVM_RELEASE,
        characters: &[
            Character {
                speaker_uuid: "d3be2066-205b-47f6-8818-1d93a9ca9cef",
                name: "夜語トバリ",
                credit: "VOICEVOX:夜語トバリ",
                terms: TOBARI_TERMS,
                restrictions: &[],
                styles: &[style(118, "ノーマル"), style(119, "明るい"), style(120, "哀しみ"), style(121, "呆れ")],
            },
            Character {
                speaker_uuid: "aca7de06-9ff9-49a3-9f08-9d3bc19689e5",
                name: "暁記ミタマ",
                credit: "VOICEVOX:暁記ミタマ",
                terms: TOBARI_TERMS,
                restrictions: &[],
                styles: &[style(122, "ノーマル"), style(123, "怒り"), style(124, "哀しみ"), style(125, "ささやき")],
            },
            Character {
                speaker_uuid: "cc7baa71-6c74-4399-803b-b60576176a08",
                name: "里石ユカ",
                credit: "VOICEVOX:里石ユカ（つぼみ）",
                terms: YUKA_TERMS,
                restrictions: &[],
                styles: &[style(126, "つぼみ")],
            },
        ],
    },
    VoicePack {
        model: vvm_model("voicevox-vvm-25", "VOICEVOX 25.vvm", &[VVM_TERMS, COBACO_TERMS], &[vvm("25.vvm", 60022590, "735e9d62928d3528a31d194d495b860ac2ec20aa978630311b29dc6be0d2de6a")]),
        release: VVM_RELEASE,
        characters: &[Character {
            speaker_uuid: "0d1745d9-ba28-4bf1-b792-3e670ee980ee",
            name: "ブイブイ・コバコ",
            credit: "VOICEVOX:ブイブイ・コバコ",
            terms: COBACO_TERMS,
            restrictions: &[],
            styles: &[style(127, "ノーマル")],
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
        let packs: Vec<(&str, Vec<&str>, Vec<&str>)> = VOICE_PACKS.iter().filter(|pack| !pack.restrictions().is_empty()).map(|pack| (pack.model.id, names(pack), pack.restrictions())).collect();
        assert_eq!(
            packs,
            [
                ("voicevox-vvm-0", vec!["四国めたん", "ずんだもん", "春日部つむぎ", "雨晴はう"], vec![NO_VOICE_CONVERSION]),
                ("voicevox-vvm-6", vec!["No.7"], vec![PERSONAL_NON_COMMERCIAL]),
                ("voicevox-vvm-7", vec!["後鬼"], vec![COMPANY_USE_NEEDS_PERMISSION]),
                ("voicevox-vvm-11", vec!["櫻歌ミコ", "ナースロボ＿タイプＴ"], vec![NO_VOICE_CONVERSION]),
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

    // A character split over several packs is the same character in each, with other styles.
    #[test]
    fn a_character_in_several_packs_is_the_same_in_each() {
        let mut split: Vec<(&str, Vec<&str>)> = Vec::new();
        for character in VOICE_PACKS.iter().flat_map(|pack| pack.characters) {
            let all: Vec<Character> = VOICE_PACKS.iter().flat_map(|pack| pack.characters).filter(|c| c.speaker_uuid == character.speaker_uuid).map(|c| Character { styles: &[], ..*c }).collect();
            assert!(all.iter().all(|c| *c == all[0]), "{}", character.name);
            if all.len() > 1 && !split.iter().any(|(name, _)| *name == character.name) {
                let packs = VOICE_PACKS.iter().filter(|pack| pack.characters.iter().any(|c| c.speaker_uuid == character.speaker_uuid)).map(|pack| pack.model.id).collect();
                split.push((character.name, packs));
            }
        }
        assert_eq!(
            split,
            [
                ("四国めたん", vec!["voicevox-vvm-0", "voicevox-vvm-5"]),
                ("ずんだもん", vec!["voicevox-vvm-0", "voicevox-vvm-5", "voicevox-vvm-15"]),
                ("九州そら", vec!["voicevox-vvm-2", "voicevox-vvm-5"]),
                ("玄野武宏", vec!["voicevox-vvm-4", "voicevox-vvm-10"]),
                ("後鬼", vec!["voicevox-vvm-7", "voicevox-vvm-16"]),
                ("猫使アル", vec!["voicevox-vvm-13", "voicevox-vvm-21"]),
                ("猫使ビィ", vec!["voicevox-vvm-13", "voicevox-vvm-21"]),
                ("あんこもん", vec!["voicevox-vvm-22", "voicevox-vvm-23"]),
            ]
        );
    }

    // Every talk model of the release is offered, once, in the order of its file (decision ★1 (a)
    // of PR #1778): 26 packs and 44 characters, the representative pack first.
    #[test]
    fn every_talk_model_of_the_release_is_offered() {
        let files: Vec<&str> = VOICE_PACKS.iter().map(|pack| pack.model.artifacts[0].filename).collect();
        let expected: Vec<String> = (0..26).map(|n| format!("{n}.vvm")).collect();
        assert_eq!(files, expected);
        let mut characters: Vec<&str> = VOICE_PACKS.iter().flat_map(|pack| pack.characters).map(|c| c.speaker_uuid).collect();
        characters.sort_unstable();
        characters.dedup();
        assert_eq!(characters.len(), 44);
        // The credits that differ from the name, and the pages that moved from where TERMS.txt says.
        let credit = |style| character_of_style(style).map(|(_, c)| (c.credit, c.terms));
        assert_eq!(credit(126), Some(("VOICEVOX:里石ユカ（つぼみ）", YUKA_TERMS)));
        assert_eq!(credit(9).map(|(_, terms)| terms), Some("https://www.canon-voice.com/terms/"));
        assert_eq!(credit(99).map(|(_, terms)| terms), Some("https://litmus9.com/voicebank"));
        // ナースロボ＿タイプＴ's terms forbid turning its audio into another voice with an AI voice changer.
        assert_eq!(character_of_style(47).map(|(_, c)| c.restrictions), Some([NO_VOICE_CONVERSION].as_slice()));
    }

    fn pack_with(characters: &'static [Character]) -> VoicePack {
        VoicePack { model: VOICE_PACKS[0].model, release: VVM_RELEASE, characters }
    }

    const fn stub_character(restrictions: &'static [&'static str]) -> Character {
        Character {
            speaker_uuid: "00000000-0000-0000-0000-000000000000",
            name: "stub",
            credit: "VOICEVOX:stub",
            terms: VVM_TERMS,
            restrictions,
            styles: &[],
        }
    }

    #[test]
    fn restrictions_keep_first_seen_order_across_non_adjacent_duplicates() {
        const ACROSS: &[Character] = &[
            stub_character(&[NO_AUDIO_WORKS]),
            stub_character(&[NO_VOICE_CONVERSION]),
            stub_character(&[NO_AUDIO_WORKS, PERSONAL_NON_COMMERCIAL]),
        ];
        assert_eq!(pack_with(ACROSS).restrictions(), [NO_AUDIO_WORKS, NO_VOICE_CONVERSION, PERSONAL_NON_COMMERCIAL]);

        const WITHIN: &[Character] = &[stub_character(&[
            NO_VOICE_CONVERSION,
            NO_VOICE_CONVERSION,
            NO_AUDIO_WORKS,
            NO_VOICE_CONVERSION,
        ])];
        assert_eq!(pack_with(WITHIN).restrictions(), [NO_VOICE_CONVERSION, NO_AUDIO_WORKS]);
    }

    #[test]
    fn restrictions_cover_empty_packs_and_five_character_packs() {
        assert!(pack_with(&[]).restrictions().is_empty());
        const FIVE: &[Character] = &[
            stub_character(&[COMPANY_USE_NEEDS_PERMISSION, NO_AUDIO_WORKS]),
            stub_character(&[NO_VOICE_CONVERSION]),
            stub_character(&[]),
            stub_character(&[PERSONAL_NON_COMMERCIAL]),
            stub_character(&[COMMERCIAL_USE_NEEDS_PERMISSION]),
        ];
        assert_eq!(
            pack_with(FIVE).restrictions(),
            [
                COMPANY_USE_NEEDS_PERMISSION,
                NO_AUDIO_WORKS,
                NO_VOICE_CONVERSION,
                PERSONAL_NON_COMMERCIAL,
                COMMERCIAL_USE_NEEDS_PERMISSION,
            ]
        );
    }

    #[test]
    fn every_style_round_trips_to_its_pack_and_character() {
        for pack in VOICE_PACKS {
            for character in pack.characters {
                for s in character.styles {
                    assert_eq!(character_of_style(s.id), Some((pack, character)), "style {}", s.id);
                }
            }
        }
    }

    #[test]
    fn unregistered_style_ids_return_none() {
        for id in [128, 256, u32::MAX] {
            assert_eq!(character_of_style(id), None, "style {id}");
        }
    }
}
