//! Text to token ids and back, as the app's tokenizers do it.
//!
//! `tokenizer.json` gives SentencePiece's normalization and segmentation, as pieces.
//! `vocab.json` gives the model's id of each piece. For M2M100 the two differ: 390 pieces
//! SentencePiece can produce are not in the model's vocabulary, and become the unknown token,
//! as in the app's `M2M100Tokenizer`. For NLLB they are the same.
//!
//! A character SentencePiece does not know comes out of it as itself, and the app looks that
//! up in `vocab.json`, which has 394 entries SentencePiece lacks (some Chinese characters
//! among them). `tokenizers` writes `<unk>` there instead, so for M2M100 such a piece is
//! turned back into its normalized text before the lookup.

use std::collections::{HashMap, HashSet};

use tokenizers::{NormalizedString, Normalizer, Tokenizer};

use crate::bundle::{Bundle, TOKENIZER, VOCABULARY};
use crate::{codes, Error, Result};

const SPACE: char = '\u{2581}';

pub(crate) struct Tokens {
    tokenizer: Tokenizer,
    ids: HashMap<String, u32>,
    /// The piece or token of each model id.
    pieces: Vec<Option<String>>,
    unknown: u32,
    m2m100: bool,
    /// For M2M100: the tokens its decoding writes as they are.
    specials: HashSet<u32>,
}

impl Tokens {
    pub fn load(bundle: &Bundle) -> Result<Tokens> {
        let invalid = || Error::new(codes::BUNDLE_INVALID);
        let manifest = bundle.manifest();
        let tokenizer = Tokenizer::from_file(bundle.path(TOKENIZER)).map_err(|_| invalid())?;
        let text = std::fs::read(bundle.path(VOCABULARY)).map_err(|_| invalid())?;
        let ids: HashMap<String, u32> = serde_json::from_slice(&text).map_err(|_| invalid())?;
        let size = ids.values().max().map_or(0, |id| *id as usize + 1);
        if size > 4_000_000 {
            return Err(invalid());
        }
        let mut pieces = vec![None; size];
        for (piece, id) in &ids {
            pieces[*id as usize] = Some(piece.clone());
        }
        let unknown = *ids.get(&manifest.unknown_token).ok_or_else(invalid)?;
        let mut specials: HashSet<u32> = ["<s>", "</s>", "<pad>", manifest.unknown_token.as_str()]
            .iter()
            .filter_map(|token| ids.get(*token).copied())
            .collect();
        for code in &manifest.languages {
            specials.insert(*ids.get(&manifest.language_token.replace("{}", code)).ok_or_else(invalid)?);
        }
        Ok(Tokens { tokenizer, ids, pieces, unknown, m2m100: manifest.family == "m2m100", specials })
    }

    pub fn id(&self, token: &str) -> Option<u32> {
        self.ids.get(token).copied()
    }

    /// The ids of the pieces of `text`, without the language and end tokens.
    pub fn encode(&self, text: &str) -> Result<Vec<u32>> {
        let failed = || Error::new(codes::TOKENIZER_FAILED);
        let encoding = self.tokenizer.encode(text, false).map_err(|_| failed())?;
        let unknown = self.piece(self.unknown).to_owned();
        let mut ids = Vec::with_capacity(encoding.get_tokens().len());
        for (piece, &(start, end)) in encoding.get_tokens().iter().zip(encoding.get_offsets()) {
            let id = if self.m2m100 && *piece == unknown {
                // The text this unknown piece stands for, as SentencePiece would give it.
                let surface = self.normalized(text.get(start..end).ok_or_else(failed)?)?;
                self.id(&surface)
            } else {
                self.id(piece)
            };
            ids.push(id.unwrap_or(self.unknown));
        }
        Ok(ids)
    }

    fn normalized(&self, text: &str) -> Result<String> {
        let mut normalized = NormalizedString::from(text);
        if let Some(normalizer) = self.tokenizer.get_normalizer() {
            normalizer.normalize(&mut normalized).map_err(|_| Error::new(codes::TOKENIZER_FAILED))?;
        }
        Ok(normalized.get().to_owned())
    }

    /// The text of model ids, special tokens written as they are.
    pub fn decode(&self, ids: &[u32]) -> Result<String> {
        if !self.m2m100 {
            // NLLB's ids are the tokenizer's own; the app decodes with it directly.
            return self.tokenizer.decode(ids, false).map_err(|_| Error::new(codes::TOKENIZER_FAILED));
        }
        let unknown = self.piece(self.unknown);
        let mut text = String::new();
        let mut run: Vec<&str> = Vec::new();
        for id in ids {
            let piece = self.pieces.get(*id as usize).and_then(Option::as_deref).unwrap_or(unknown);
            if self.specials.contains(id) {
                text += &sentencepiece_text(&run);
                text += piece;
                run.clear();
            } else {
                run.push(piece);
            }
        }
        text += &sentencepiece_text(&run);
        Ok(text.trim().to_owned())
    }

    fn piece(&self, id: u32) -> &str {
        self.pieces.get(id as usize).and_then(Option::as_deref).unwrap_or("<unk>")
    }
}

/// SentencePiece's decoding of pieces: the word boundary mark becomes a space, and the one
/// that begins the text, which encoding added, goes.
pub(crate) fn sentencepiece_text(pieces: &[&str]) -> String {
    let mut text = String::new();
    for (index, piece) in pieces.iter().enumerate() {
        let piece = if index == 0 { piece.strip_prefix(SPACE).unwrap_or(piece) } else { piece };
        text.extend(piece.chars().map(|c| if c == SPACE { ' ' } else { c }));
    }
    text
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::{sentencepiece_text, Tokens};
    use crate::model_folders::{Model, TOKENIZER};
    use crate::{codes, Bundle};

    #[test]
    fn pieces_become_words() {
        assert_eq!(sentencepiece_text(&["\u{2581}Hello", ",", "\u{2581}wor", "ld", "!"]), "Hello, world!");
        assert_eq!(sentencepiece_text(&["\u{2581}", "こんにちは", "\u{2581}今日"]), "こんにちは 今日");
        assert_eq!(sentencepiece_text(&[]), "");
    }

    fn load(model: &Model) -> Result<Tokens, &'static str> {
        let folder = model.write();
        Tokens::load(&Bundle::open(&folder.0).unwrap()).map_err(|error| error.code)
    }

    fn tokens(model: &Model) -> Tokens {
        load(model).unwrap_or_else(|code| panic!("the model's tokens did not load: {code}"))
    }

    /// The model's ids of `pieces`, by `vocab.json`.
    fn ids(model: &Model, pieces: &[&str]) -> Vec<u32> {
        let vocabulary = model.vocabulary();
        pieces.iter().map(|piece| vocabulary[*piece].as_u64().unwrap() as u32).collect()
    }

    #[test]
    fn m2m100_takes_each_pieces_id_from_the_models_own_vocabulary() {
        let model = Model::m2m100();
        let tokens = tokens(&model);
        assert_eq!(tokens.encode("Hello, world").unwrap(), ids(&model, &["\u{2581}Hello", ",", "\u{2581}wor", "ld"]));
        // The tokenizer's own ids differ (▁Hello is 17 there): they are never used.
        assert_eq!(tokens.id("\u{2581}Hello"), Some(5));
        // A piece the tokenizer makes and the model lacks is the unknown token, as in the app.
        assert_eq!(tokens.encode("world!").unwrap(), ids(&model, &["\u{2581}wor", "ld", "<unk>"]));
    }

    #[test]
    fn m2m100_looks_up_a_character_the_tokenizer_lacks_by_its_normalized_text() {
        let model = Model::m2m100();
        let tokens = tokens(&model);
        // The tokenizer writes <unk> for a character it does not know; SentencePiece gives the
        // character itself, normalized, and the app finds it in vocab.json. Ｘ normalizes to X.
        assert_eq!(tokens.encode("Ｘ").unwrap(), ids(&model, &["\u{2581}", "X"]));
        assert_eq!(tokens.encode("X").unwrap(), ids(&model, &["\u{2581}", "X"]));
        // A character that vocab.json lacks too is the unknown token.
        assert_eq!(tokens.encode("☃").unwrap(), ids(&model, &["\u{2581}", "<unk>"]));
        // A tokenizer without a normalization: the character is looked up as it is written.
        let mut plain = Model::m2m100();
        let mut tokenizer: Value = serde_json::from_slice(&plain.files[TOKENIZER]).unwrap();
        tokenizer["normalizer"] = Value::Null;
        plain.files.insert(TOKENIZER.to_string(), tokenizer.to_string().into_bytes());
        let tokens = self::tokens(&plain);
        assert_eq!(tokens.encode("Ｘ").unwrap(), ids(&plain, &["\u{2581}", "<unk>"]));
        assert_eq!(tokens.encode("X").unwrap(), ids(&plain, &["\u{2581}", "X"]));
    }

    #[test]
    fn nllb_takes_the_tokenizers_ids_and_keeps_its_unknown_token() {
        let model = Model::nllb();
        let tokens = tokens(&model);
        assert_eq!(tokens.encode("Hello, world!").unwrap(), ids(&model, &["\u{2581}Hello", ",", "\u{2581}wor", "ld", "!"]));
        assert_eq!(tokens.encode("Ｘ").unwrap(), ids(&model, &["\u{2581}", "<unk>"]));
    }

    #[test]
    fn m2m100_decodes_pieces_into_words_and_writes_special_tokens_as_they_are() {
        let model = Model::m2m100();
        let tokens = tokens(&model);
        let text = |pieces: &[&str]| tokens.decode(&ids(&model, pieces)).unwrap();
        assert_eq!(text(&["\u{2581}Hello", ",", "\u{2581}wor", "ld"]), "Hello, world");
        assert_eq!(tokens.decode(&tokens.encode("Hello, world").unwrap()).unwrap(), "Hello, world");
        // As the app's M2M100Tokenizer: the pieces on each side of a special token are decoded
        // apart, each without the space its first piece begins with.
        assert_eq!(text(&["\u{2581}Hello", "<unk>", "\u{2581}wor", "ld"]), "Hello<unk>world");
        assert_eq!(text(&["__ja__", "\u{2581}Hello"]), "__ja__Hello");
        assert_eq!(text(&["\u{2581}", "\u{2581}Hello", "\u{2581}"]), "Hello");
        // An id the vocabulary does not have reads as the unknown piece.
        assert_eq!(tokens.decode(&[5, 9999]).unwrap(), "Hello<unk>");
        assert_eq!(tokens.decode(&[]).unwrap(), "");
    }

    #[test]
    fn nllb_decodes_with_the_tokenizer() {
        let model = Model::nllb();
        let tokens = tokens(&model);
        assert_eq!(tokens.decode(&ids(&model, &["\u{2581}Hello", ",", "\u{2581}wor", "ld", "!"])).unwrap(), "Hello, world!");
        assert_eq!(tokens.decode(&tokens.encode("Hello, world!").unwrap()).unwrap(), "Hello, world!");
    }

    #[test]
    fn a_vocabulary_without_the_unknown_or_a_language_token_is_refused() {
        for token in ["<unk>", "__ja__"] {
            let mut model = Model::m2m100();
            let mut vocabulary = model.vocabulary();
            vocabulary.remove(token);
            model.set_vocabulary(vocabulary);
            assert_eq!(load(&model).err(), Some(codes::BUNDLE_INVALID), "{token}");
        }
        // The other special tokens are not required.
        let mut model = Model::m2m100();
        let mut vocabulary = model.vocabulary();
        vocabulary.remove("<pad>");
        model.set_vocabulary(vocabulary);
        assert!(load(&model).is_ok());
    }

    #[test]
    fn tokenizer_files_that_cannot_be_read_are_refused() {
        let edits: [(&str, Value); 4] = [
            (TOKENIZER, json!("not a tokenizer")),
            ("vocab.json", json!(["<unk>", "__en__", "__ja__"])),
            ("vocab.json", json!({"<unk>": -1, "__en__": 1, "__ja__": 2})),
            // An id this large would make the table of pieces too large to hold.
            ("vocab.json", json!({"<unk>": 0, "__en__": 1, "__ja__": 4_000_000})),
        ];
        for (index, (name, content)) in edits.into_iter().enumerate() {
            let mut model = Model::m2m100();
            model.files.insert(name.to_string(), content.to_string().into_bytes());
            assert_eq!(load(&model).err(), Some(codes::BUNDLE_INVALID), "edit {index}");
        }
    }
}
