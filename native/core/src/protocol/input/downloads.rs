//! Model download and user-model requests decoded at the IPC boundary (#1476).
//!
//! Each request keeps the exact field checks and error-code precedence of `controller::downloads`
//! and `astarot_ops::downloads`.

use super::{FromRequest, exactly};
use crate::errors::UiErrorCode;
use astarot_ops::downloads::{catalog, user_models};
use serde_json::{Value, json};
use std::path::Path;

const USER_MODEL_PATH_LIMIT: usize = 4096;

/// `/run/refresh_model_download_hardware`: accepts only `null` or `{}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HardwareRefreshRequest;

impl FromRequest for Option<HardwareRefreshRequest> {
    fn from_request(data: &Value) -> Self {
        (data.is_null() || *data == json!({})).then_some(HardwareRefreshRequest)
    }
}

fn parse_acknowledged(value: &Value) -> Option<Vec<&'static str>> {
    let mut kinds = Vec::new();
    for item in value.as_array()? {
        let kind = catalog::RESTRICTIONS.into_iter().find(|k| item.as_str() == Some(*k))?;
        if kinds.contains(&kind) {
            return None;
        }
        kinds.push(kind);
    }
    Some(kinds)
}

/// `/run/start_model_download`: `{id, consent: true, catalog_version, acknowledged?}`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StartModelDownloadRequest {
    pub raw: Value,
}

impl FromRequest for Result<StartModelDownloadRequest, &'static str> {
    fn from_request(data: &Value) -> Self {
        const REQUIRED: [&str; 3] = ["id", "consent", "catalog_version"];
        let fields = data
            .as_object()
            .filter(|o| REQUIRED.iter().all(|k| o.contains_key(*k)) && o.keys().all(|k| REQUIRED.contains(&k.as_str()) || k == "acknowledged"))
            .ok_or(UiErrorCode::DownloadRequestInvalid.as_str())?;
        if fields.get("acknowledged").is_some_and(|v| parse_acknowledged(v).is_none()) {
            return Err(UiErrorCode::DownloadRequestInvalid.as_str());
        }
        if fields["consent"] != Value::Bool(true) {
            return Err("consent_required");
        }
        Ok(StartModelDownloadRequest { raw: data.clone() })
    }
}

/// `/run/check_model_download` and `/run/verify_model_download`: `{id, catalog_version}`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModelCatalogRequest {
    pub raw: Value,
}

impl FromRequest for Option<ModelCatalogRequest> {
    fn from_request(data: &Value) -> Self {
        let _ = exactly(data, &["id", "catalog_version"])?;
        Some(ModelCatalogRequest { raw: data.clone() })
    }
}

/// `/run/cancel_model_download`: `{id, job_id}`, both non-empty strings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CancelModelDownloadRequest {
    pub id: String,
    pub job_id: String,
}

impl FromRequest for Option<CancelModelDownloadRequest> {
    fn from_request(data: &Value) -> Self {
        let fields = exactly(data, &["id", "job_id"])?;
        let text = |key: &str| fields[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        Some(CancelModelDownloadRequest { id: text("id")?, job_id: text("job_id")? })
    }
}

/// `/run/apply_model_download`: `{id, job_id, expected}` with optional `"source": "speaker"` and
/// optional `"select_if_empty": true`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ApplyModelDownloadRequest {
    pub id: String,
    pub job_id: String,
    pub expected: Value,
    pub listening: bool,
    pub select_if_empty: bool,
}

impl FromRequest for Option<ApplyModelDownloadRequest> {
    fn from_request(data: &Value) -> Self {
        const REQUIRED: [&str; 3] = ["id", "job_id", "expected"];
        let fields = data.as_object()?;
        let listening = match fields.get("source") {
            None => false,
            Some(Value::String(source)) if source == "speaker" => true,
            Some(_) => return None,
        };
        let select_if_empty = match fields.get("select_if_empty") {
            None => false,
            Some(Value::Bool(true)) => true,
            Some(_) => return None,
        };
        if fields.len() != REQUIRED.len() + usize::from(listening) + usize::from(select_if_empty)
            || !REQUIRED.iter().all(|k| fields.contains_key(*k))
        {
            return None;
        }
        let text = |key: &str| fields[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        Some(ApplyModelDownloadRequest {
            id: text("id")?,
            job_id: text("job_id")?,
            expected: fields["expected"].clone(),
            listening,
            select_if_empty,
        })
    }
}

/// `/run/register_user_model`: `{target, name, paths: {role: path}}`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RegisterUserModelRequest {
    pub raw: Value,
}

impl FromRequest for Result<RegisterUserModelRequest, &'static str> {
    fn from_request(data: &Value) -> Self {
        let fields = exactly(data, &["target", "name", "paths"]).ok_or(UiErrorCode::UserModelInvalid.as_str())?;
        let target = fields["target"].as_str().filter(|t| user_models::registrable(t)).ok_or(UiErrorCode::UserModelInvalid.as_str())?;
        let paths = fields["paths"].as_object().ok_or(UiErrorCode::UserModelInvalid.as_str())?;
        let _name = fields["name"].as_str().filter(|n| user_models::valid_name(n)).ok_or("user_model_name_invalid")?;
        let roles = user_models::suffixes(target);
        if !paths.contains_key("model") || !paths.keys().all(|k| roles.iter().any(|(r, _)| r == k)) {
            return Err(UiErrorCode::UserModelInvalid.as_str());
        }
        for (role, path) in paths {
            let path = path
                .as_str()
                .filter(|p| !p.is_empty() && p.len() <= USER_MODEL_PATH_LIMIT && !p.contains('\0') && *p == p.trim() && Path::new(p).is_absolute())
                .ok_or("user_model_path_invalid")?;
            let suffix = roles.iter().find(|(r, _)| r == role).map(|(_, s)| *s).unwrap_or_default();
            if !path.to_lowercase().ends_with(suffix) {
                return Err("user_model_file_type");
            }
        }
        Ok(RegisterUserModelRequest { raw: data.clone() })
    }
}

/// `/run/remove_user_model`: `{id}` where `id` is a string.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RemoveUserModelRequest {
    pub raw: Value,
}

impl FromRequest for Option<RemoveUserModelRequest> {
    fn from_request(data: &Value) -> Self {
        let fields = exactly(data, &["id"])?;
        let _ = fields["id"].as_str()?;
        Some(RemoveUserModelRequest { raw: data.clone() })
    }
}

/// `/run/apply_user_model`: `{id, expected}` where `id` is a non-empty string.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ApplyUserModelRequest {
    pub id: String,
    pub expected: Value,
}

impl FromRequest for Option<ApplyUserModelRequest> {
    fn from_request(data: &Value) -> Self {
        let fields = exactly(data, &["id", "expected"])?;
        let id = fields["id"].as_str().filter(|s| !s.is_empty())?.to_owned();
        Some(ApplyUserModelRequest { id, expected: fields["expected"].clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_refresh_accepts_only_null_or_empty_object() {
        assert_eq!(Option::<HardwareRefreshRequest>::from_request(&Value::Null), Some(HardwareRefreshRequest));
        assert_eq!(Option::<HardwareRefreshRequest>::from_request(&json!({})), Some(HardwareRefreshRequest));
        for bad in [json!([]), json!(true), json!({"force": true})] {
            assert_eq!(Option::<HardwareRefreshRequest>::from_request(&bad), None, "{bad}");
        }
    }

    #[test]
    fn start_and_catalog_requests_preserve_shape_and_consent_errors() {
        let start = |v: Value| Result::<StartModelDownloadRequest, _>::from_request(&v);
        assert!(start(json!({"id": "m", "consent": true, "catalog_version": "1"})).is_ok());
        assert!(start(json!({"id": "m", "consent": true, "catalog_version": "1", "acknowledged": ["non_commercial"]})).is_ok());
        assert_eq!(start(json!({"id": "m", "consent": false, "catalog_version": "1"})).unwrap_err(), "consent_required");
        for bad in [
            json!(null),
            json!({"id": "m", "consent": true}),
            json!({"id": "m", "consent": true, "catalog_version": "1", "extra": 1}),
            json!({"id": "m", "consent": true, "catalog_version": "1", "acknowledged": ["unknown"]}),
            json!({"id": "m", "consent": true, "catalog_version": "1", "acknowledged": ["non_commercial", "non_commercial"]}),
        ] {
            assert_eq!(start(bad.clone()).unwrap_err(), UiErrorCode::DownloadRequestInvalid.as_str(), "{bad}");
        }

        let catalog = |v: Value| Option::<ModelCatalogRequest>::from_request(&v);
        assert!(catalog(json!({"id": "m", "catalog_version": "1"})).is_some());
        for bad in [json!({}), json!({"id": "m"}), json!({"id": "m", "catalog_version": "1", "extra": 1})] {
            assert!(catalog(bad.clone()).is_none(), "{bad}");
        }
    }

    #[test]
    fn cancel_and_apply_download_requests_check_required_and_optional_fields() {
        assert_eq!(
            Option::<CancelModelDownloadRequest>::from_request(&json!({"id": "m", "job_id": "j"})),
            Some(CancelModelDownloadRequest { id: "m".into(), job_id: "j".into() })
        );
        for bad in [json!({"id": "", "job_id": "j"}), json!({"id": "m", "job_id": ""}), json!({"id": "m", "job_id": "j", "extra": 1})] {
            assert_eq!(Option::<CancelModelDownloadRequest>::from_request(&bad), None, "{bad}");
        }

        let applied = Option::<ApplyModelDownloadRequest>::from_request(&json!({
            "id": "m",
            "job_id": "j",
            "expected": { "a": 1 },
            "source": "speaker",
            "select_if_empty": true
        }))
        .unwrap();
        assert_eq!(applied.id, "m");
        assert_eq!(applied.job_id, "j");
        assert_eq!(applied.expected, json!({ "a": 1 }));
        assert!(applied.listening);
        assert!(applied.select_if_empty);
        for bad in [
            json!({"id": "m", "job_id": "j"}),
            json!({"id": "m", "job_id": "j", "expected": null, "source": "mic"}),
            json!({"id": "m", "job_id": "j", "expected": null, "select_if_empty": false}),
            json!({"id": "m", "job_id": "j", "expected": null, "extra": 1}),
        ] {
            assert_eq!(Option::<ApplyModelDownloadRequest>::from_request(&bad), None, "{bad}");
        }
    }

    #[test]
    fn user_model_requests_keep_their_validation_and_error_precedence() {
        let abs = std::env::temp_dir().join("voice.pth");
        let abs_str = abs.to_string_lossy().into_owned();
        let reg = |v: Value| Result::<RegisterUserModelRequest, _>::from_request(&v);
        assert!(reg(json!({"target": "rvc", "name": "My Voice", "paths": {"model": abs_str}})).is_ok());
        assert_eq!(reg(json!({"target": "bad", "name": "x", "paths": {"model": abs_str}})).unwrap_err(), UiErrorCode::UserModelInvalid.as_str());
        assert_eq!(reg(json!({"target": "rvc", "name": "", "paths": {"model": abs_str}})).unwrap_err(), "user_model_name_invalid");
        assert_eq!(reg(json!({"target": "rvc", "name": "Voice", "paths": {"model": "relative.pth"}})).unwrap_err(), "user_model_path_invalid");
        let wrong_ext = std::env::temp_dir().join("voice.bin").to_string_lossy().into_owned();
        assert_eq!(reg(json!({"target": "rvc", "name": "Voice", "paths": {"model": wrong_ext}})).unwrap_err(), "user_model_file_type");

        assert!(Option::<RemoveUserModelRequest>::from_request(&json!({"id": "user-1"})).is_some());
        assert!(Option::<RemoveUserModelRequest>::from_request(&json!({"id": 1})).is_none());
        assert!(Option::<RemoveUserModelRequest>::from_request(&json!({"id": "user-1", "extra": 1})).is_none());

        assert_eq!(
            Option::<ApplyUserModelRequest>::from_request(&json!({"id": "user-1", "expected": "old"})),
            Some(ApplyUserModelRequest { id: "user-1".into(), expected: json!("old") })
        );
        for bad in [json!({"id": "", "expected": null}), json!({"id": "user-1"}), json!({"id": "user-1", "expected": null, "extra": 1})] {
            assert_eq!(Option::<ApplyUserModelRequest>::from_request(&bad), None, "{bad}");
        }
    }
}
