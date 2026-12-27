//! Catalog requests use the same field checks and error codes as the on-disk catalogs.
//! The secret stays outside the normalized row and is never included in Debug output.

use super::{FromRequest, exactly};
use astarot_ops::downloads::{transcription_catalog as speech, translation_catalog as translation};
use serde_json::{Value, json};

pub(crate) struct CatalogId(pub String);

impl FromRequest for Option<CatalogId> {
    fn from_request(data: &Value) -> Self {
        Some(CatalogId(exactly(data, &["id"])?["id"].as_str()?.to_owned()))
    }
}

pub(crate) struct ApiEntry {
    pub url: String,
    pub key: Option<String>,
    pub row: Value,
}

pub(crate) enum TranslationEntry {
    Api(ApiEntry),
    Engine(Value),
}

fn api_request(data: &Value, invalid: &'static str) -> Result<(Value, Option<String>), &'static str> {
    let mut fields = data.as_object().ok_or(invalid)?.clone();
    let key = match fields.remove("auth_key") {
        Some(Value::String(key)) => Some(key.trim().to_owned()).filter(|s| !s.is_empty()),
        None | Some(Value::Null) => None,
        Some(_) => return Err(invalid),
    };
    // Only the secret store can confirm that the key was saved.
    fields.insert("key".into(), json!(false));
    Ok((Value::Object(fields), key))
}

impl FromRequest for Result<ApiEntry, &'static str> {
    fn from_request(data: &Value) -> Self {
        let (request, key) = api_request(data, speech::codes::INVALID)?;
        let row = speech::TranscriptionCatalog::normalize(&request).map_err(|e| e.code().unwrap_or(speech::codes::WRITE_FAILED))?;
        let url = row["url"].as_str().ok_or(speech::codes::URL_INVALID)?.to_owned();
        Ok(ApiEntry { url, key, row })
    }
}

impl FromRequest for Result<TranslationEntry, &'static str> {
    fn from_request(data: &Value) -> Self {
        let normalize = |request: &Value| {
            translation::TranslationCatalog::normalize(request).map_err(|e| e.code().unwrap_or(translation::codes::WRITE_FAILED))
        };
        if data["group"] != "api" {
            return normalize(data).map(TranslationEntry::Engine);
        }
        let (mut request, key) = api_request(data, translation::codes::INVALID)?;
        if key.is_none() {
            request["key_optional"] = json!(true);
        }
        let row = normalize(&request)?;
        let url = row["url"].as_str().ok_or(translation::codes::URL_INVALID)?.to_owned();
        Ok(TranslationEntry::Api(ApiEntry { url, key, row }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_ids_are_single_string_fields() {
        let decode = |data: Value| Option::<CatalogId>::from_request(&data).map(|id| id.0);
        assert_eq!(decode(json!({"id":" a "})).as_deref(), Some(" a "));
        for data in [json!({}), json!({"id":3}), json!({"id":"a","extra":0}), Value::Null] {
            assert_eq!(decode(data), None);
        }
    }

    #[test]
    fn registration_preserves_each_catalogs_field_errors_and_keeps_the_secret_separate() {
        let mut speech = json!({"name":"Test","protocol":"openai_compatible","url":"https://example.com","model":"test","auth_key":" secret ","key":true});
        let mut api = speech.clone();
        api["group"] = json!("api");
        let decode = Result::<ApiEntry, _>::from_request;
        let translate = Result::<TranslationEntry, _>::from_request;
        let TranslationEntry::Api(entry) = translate(&api).unwrap() else { panic!() };
        for entry in [decode(&speech).unwrap(), entry] {
            assert_eq!(entry.key.as_deref(), Some("secret"));
            assert_eq!(entry.row["key"], false);
            assert!(entry.row.get("auth_key").is_none());
        }
        for (field, value) in [("unknown", json!(1)), ("auth_key", json!(false))] {
            let mut a = api.clone();
            let mut s = speech.clone();
            a[field] = value.clone();
            s[field] = value;
            assert_eq!(translate(&a).err(), Some(translation::codes::INVALID));
            assert_eq!(decode(&s).err(), Some(speech::codes::INVALID));
        }
        speech.as_object_mut().unwrap().remove("auth_key");
        assert!(decode(&speech).unwrap().key.is_none());
        api["auth_key"] = json!(" ");
        let TranslationEntry::Api(entry) = translate(&api).unwrap() else { panic!() };
        assert_eq!(entry.row["key_optional"], true);
        for row in [&mut api, &mut speech] {
            row.as_object_mut().unwrap().remove("model");
        }
        assert_eq!(translate(&api).err(), Some(translation::codes::INVALID));
        assert_eq!(decode(&speech).err(), Some(speech::codes::INVALID));
        let folder = tempfile::tempdir().unwrap();
        let mut engine = json!({"group":"engine","name":"Local","runtime":"onnx","folder":folder.path()});
        assert!(matches!(translate(&engine), Ok(TranslationEntry::Engine(_))));
        engine["auth_key"] = Value::Null;
        assert_eq!(translate(&engine).err(), Some(translation::codes::INVALID));
    }
}
