//! Adapter, audio device, overlay, OCR capture region and tab-selection inputs decoded at the IPC
//! boundary (#3001).

use super::{FromRequest, exactly};
use crate::config::TABS;
use crate::config::schema::{is_valid_ocr_region_coords, is_valid_websocket_host_str};
use astarot_adapters::obs::settings::RawNumeric;
use astarot_vr_overlay::fonts::valid_family_name;
use serde_json::{Map, Number, Value};
use std::net::{IpAddr, Ipv6Addr};

/// A TCP/UDP port number (`1..=65535`) supplied as a JSON integer (`is_valid_port`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PortNumber(pub u16);

impl FromRequest for Option<PortNumber> {
    fn from_request(data: &Value) -> Self {
        let port = data.as_i64().filter(|_| data.is_i64())?;
        u16::try_from(port).ok().filter(|&port| port >= 1).map(PortNumber)
    }
}

/// `isValidIpAddress`: an IPv4 or IPv6 address (an IPv6 zone/scope suffix is allowed).
fn valid_ip(text: &str) -> bool {
    if text.parse::<IpAddr>().is_ok() {
        return true;
    }
    match text.split_once('%') {
        Some((address, scope)) => !scope.is_empty() && !scope.contains('%') && address.parse::<Ipv6Addr>().is_ok(),
        None => false,
    }
}

/// `/set/data/osc_ip_address`: a validated IPv4/IPv6 string, a non-negative integer (which the
/// handler refuses with `VALIDATION_CANNOT_SET_IP`), or any other invalid value
/// (`VALIDATION_INVALID_IP`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OscIpAddressInput {
    Valid(String),
    Numeric,
    Invalid,
}

impl FromRequest for OscIpAddressInput {
    fn from_request(data: &Value) -> Self {
        if let Some(ip) = data.as_str().filter(|ip| valid_ip(ip)) {
            return Self::Valid(ip.to_owned());
        }
        if data.is_u64() {
            Self::Numeric
        } else {
            Self::Invalid
        }
    }
}

/// `/set/data/websocket_host`: a validated IPv4 address excluding `0.0.0.0`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WebSocketHostInput(pub String);

impl FromRequest for Option<WebSocketHostInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|host| is_valid_websocket_host_str(host))
            .map(|host| WebSocketHostInput(host.to_owned()))
    }
}

/// `/set/data/obs_browser_source_{max_messages,display_duration,fadeout_duration,font_size,
/// font_outline_thickness}`: an integer or decimal text string for `parse_numeric_setting`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ObsNumericInput {
    Int(i64),
    Text(String),
}

impl ObsNumericInput {
    pub(crate) fn as_raw(&self) -> RawNumeric<'_> {
        match self {
            Self::Int(value) => RawNumeric::Int(*value),
            Self::Text(text) => RawNumeric::Text(text),
        }
    }
}

impl FromRequest for Option<ObsNumericInput> {
    fn from_request(data: &Value) -> Self {
        match data {
            Value::Number(n) if n.is_i64() => n.as_i64().map(ObsNumericInput::Int),
            Value::String(text) => Some(ObsNumericInput::Text(text.clone())),
            _ => None,
        }
    }
}

/// `/set/data/selected_{mic,speaker}_device`: a device display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeviceNameInput(pub String);

impl FromRequest for Option<DeviceNameInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str().map(|name| DeviceNameInput(name.to_owned()))
    }
}

/// `/set/data/selected_{mic,speaker}_device_id`: a non-empty device identifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeviceIdInput(pub String);

impl FromRequest for Option<DeviceIdInput> {
    fn from_request(data: &Value) -> Self {
        data.as_str()
            .filter(|id| !id.is_empty())
            .map(|id| DeviceIdInput(id.to_owned()))
    }
}

/// `/set/data/selected_mic_host`: a host name string, an unhashable container (answered with 500),
/// or any other non-string scalar (rolled back with 400).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MicHostInput {
    Name(String),
    Unhashable,
    Invalid,
}

impl FromRequest for MicHostInput {
    fn from_request(data: &Value) -> Self {
        match data {
            Value::String(name) => Self::Name(name.clone()),
            Value::Array(_) | Value::Object(_) => Self::Unhashable,
            _ => Self::Invalid,
        }
    }
}

/// `/run/send_text_overlay`: sample text rendered on active VR subtitle logs, together with the
/// echoed reply payload.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverlaySampleText {
    pub text: String,
    pub echo: Value,
}

impl FromRequest for OverlaySampleText {
    fn from_request(data: &Value) -> Self {
        let text = match data {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        Self { text, echo: data.clone() }
    }
}

/// `/set/data/overlay_font_family`: a trimmed valid font family name, or empty for automatic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OverlayFontFamily(pub String);

impl FromRequest for Option<OverlayFontFamily> {
    fn from_request(data: &Value) -> Self {
        let family = data.as_str()?.trim();
        if !family.is_empty() && !valid_family_name(family) {
            return None;
        }
        Some(OverlayFontFamily(family.to_owned()))
    }
}

/// `/set/data/selected_tab_no`: one of [`TABS`] (`"1"`, `"2"`, `"3"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TabNoChoice(pub &'static str);

impl FromRequest for Option<TabNoChoice> {
    fn from_request(data: &Value) -> Self {
        let raw = data.as_str()?;
        TABS.iter().copied().find(|&tab| tab == raw).map(TabNoChoice)
    }
}

/// `/set/data/ocr_capture_region` and `/set/data/ocr_vr_capture_region`: a validated capture area
/// whose floating-point coordinates are rounded to four decimal places while preserving integer vs
/// decimal JSON numbers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CaptureRegionInput {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

impl CaptureRegionInput {
    pub(crate) const FIELDS: [&str; 4] = ["x", "y", "width", "height"];

    pub(crate) fn to_value(&self) -> Value {
        let mut map = Map::with_capacity(4);
        map.insert("x".into(), Value::Number(self.x.clone()));
        map.insert("y".into(), Value::Number(self.y.clone()));
        map.insert("width".into(), Value::Number(self.width.clone()));
        map.insert("height".into(), Value::Number(self.height.clone()));
        Value::Object(map)
    }
}

fn round_region_number(value: &Value) -> Option<Number> {
    let number = value.as_number()?;
    if number.is_f64() {
        let rounded = crate::config::round_decimal(number.as_f64()?, 4);
        Some(Number::from_f64(rounded).unwrap_or_else(|| number.clone()))
    } else {
        Some(number.clone())
    }
}

impl FromRequest for Option<CaptureRegionInput> {
    fn from_request(data: &Value) -> Self {
        let fields = exactly(data, &CaptureRegionInput::FIELDS)?;
        let x = round_region_number(&fields["x"])?;
        let y = round_region_number(&fields["y"])?;
        let width = round_region_number(&fields["width"])?;
        let height = round_region_number(&fields["height"])?;
        if !is_valid_ocr_region_coords(x.as_f64()?, y.as_f64()?, width.as_f64()?, height.as_f64()?) {
            return None;
        }
        Some(CaptureRegionInput { x, y, width, height })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn port_number_accepts_only_in_range_integers() {
        assert_eq!(Option::<PortNumber>::from_request(&json!(1)), Some(PortNumber(1)));
        assert_eq!(Option::<PortNumber>::from_request(&json!(9000)), Some(PortNumber(9000)));
        assert_eq!(Option::<PortNumber>::from_request(&json!(65535)), Some(PortNumber(65535)));
        for bad in [json!(0), json!(-1), json!(65536), json!(9000.0), json!("9000"), json!(true), json!(null)] {
            assert_eq!(Option::<PortNumber>::from_request(&bad), None, "{bad}");
        }
    }

    #[test]
    fn osc_ip_address_distinguishes_valid_numeric_and_invalid() {
        assert_eq!(OscIpAddressInput::from_request(&json!("127.0.0.1")), OscIpAddressInput::Valid("127.0.0.1".into()));
        assert_eq!(OscIpAddressInput::from_request(&json!("::1")), OscIpAddressInput::Valid("::1".into()));
        assert_eq!(OscIpAddressInput::from_request(&json!("fe80::1%eth0")), OscIpAddressInput::Valid("fe80::1%eth0".into()));
        assert_eq!(OscIpAddressInput::from_request(&json!(12345)), OscIpAddressInput::Numeric);
        for bad in [json!(""), json!("not-an-ip"), json!("fe80::1%"), json!("fe80::1%a%b"), json!(-1), json!(null), json!(true)] {
            assert_eq!(OscIpAddressInput::from_request(&bad), OscIpAddressInput::Invalid, "{bad}");
        }
    }

    #[test]
    fn websocket_host_rejects_unspecified_and_non_ipv4() {
        assert_eq!(Option::<WebSocketHostInput>::from_request(&json!("127.0.0.1")), Some(WebSocketHostInput("127.0.0.1".into())));
        assert_eq!(Option::<WebSocketHostInput>::from_request(&json!("192.168.1.10")), Some(WebSocketHostInput("192.168.1.10".into())));
        for bad in [json!("0.0.0.0"), json!("::1"), json!("localhost"), json!(" 127.0.0.1 "), json!(127), json!(null)] {
            assert_eq!(Option::<WebSocketHostInput>::from_request(&bad), None, "{bad}");
        }
    }

    #[test]
    fn obs_numeric_input_accepts_integers_and_strings_only() {
        assert_eq!(Option::<ObsNumericInput>::from_request(&json!(12)), Some(ObsNumericInput::Int(12)));
        assert_eq!(Option::<ObsNumericInput>::from_request(&json!("24")), Some(ObsNumericInput::Text("24".into())));
        for bad in [json!(12.5), json!(true), json!(null), json!([])] {
            assert_eq!(Option::<ObsNumericInput>::from_request(&bad), None, "{bad}");
        }
    }

    #[test]
    fn device_and_host_inputs_match_handler_rules() {
        assert_eq!(Option::<DeviceNameInput>::from_request(&json!("Mic 1")), Some(DeviceNameInput("Mic 1".into())));
        assert_eq!(Option::<DeviceNameInput>::from_request(&json!("")), Some(DeviceNameInput(String::new())));
        assert_eq!(Option::<DeviceNameInput>::from_request(&json!(1)), None);

        assert_eq!(Option::<DeviceIdInput>::from_request(&json!("id-1")), Some(DeviceIdInput("id-1".into())));
        assert_eq!(Option::<DeviceIdInput>::from_request(&json!("")), None);
        assert_eq!(Option::<DeviceIdInput>::from_request(&json!(null)), None);

        assert_eq!(MicHostInput::from_request(&json!("WASAPI")), MicHostInput::Name("WASAPI".into()));
        assert_eq!(MicHostInput::from_request(&json!([])), MicHostInput::Unhashable);
        assert_eq!(MicHostInput::from_request(&json!({})), MicHostInput::Unhashable);
        assert_eq!(MicHostInput::from_request(&json!(1)), MicHostInput::Invalid);
        assert_eq!(MicHostInput::from_request(&json!(null)), MicHostInput::Invalid);
    }

    #[test]
    fn overlay_and_tab_inputs_validate_at_boundary() {
        let sample = OverlaySampleText::from_request(&json!("sample"));
        assert_eq!(sample.text, "sample");
        assert_eq!(sample.echo, json!("sample"));
        let null_sample = OverlaySampleText::from_request(&json!(null));
        assert_eq!(null_sample.text, "");
        assert_eq!(null_sample.echo, json!(null));
        let num_sample = OverlaySampleText::from_request(&json!(42));
        assert_eq!(num_sample.text, "42");
        assert_eq!(num_sample.echo, json!(42));

        assert_eq!(Option::<OverlayFontFamily>::from_request(&json!("  ")), Some(OverlayFontFamily(String::new())));
        assert_eq!(Option::<OverlayFontFamily>::from_request(&json!("  Noto Sans  ")), Some(OverlayFontFamily("Noto Sans".into())));
        assert_eq!(Option::<OverlayFontFamily>::from_request(&json!("bad\nfont")), None);
        assert_eq!(Option::<OverlayFontFamily>::from_request(&json!(123)), None);

        assert_eq!(Option::<TabNoChoice>::from_request(&json!("1")), Some(TabNoChoice("1")));
        assert_eq!(Option::<TabNoChoice>::from_request(&json!("3")), Some(TabNoChoice("3")));
        for bad in [json!("0"), json!("4"), json!(1), json!(null)] {
            assert_eq!(Option::<TabNoChoice>::from_request(&bad), None, "{bad}");
        }
    }

    #[test]
    fn capture_region_rounds_floats_preserves_ints_and_checks_bounds() {
        let parsed = Option::<CaptureRegionInput>::from_request(&json!({
            "x": 0.123456789,
            "y": 0,
            "width": 0.5,
            "height": 1
        }))
        .unwrap();
        assert_eq!(parsed.to_value().to_string(), r#"{"x":0.1235,"y":0,"width":0.5,"height":1}"#);

        for bad in [
            json!({"x": 0.1, "y": 0.1, "width": 0.5}),
            json!({"x": 0.1, "y": 0.1, "width": 0.5, "height": 0.5, "extra": 0}),
            json!({"x": -0.1, "y": 0.0, "width": 0.5, "height": 0.5}),
            json!({"x": 0.6, "y": 0.0, "width": 0.5, "height": 0.5}),
            json!({"x": 0.0, "y": 0.0, "width": 0.01, "height": 0.5}),
            json!({"x": "0.0", "y": 0.0, "width": 0.5, "height": 0.5}),
            json!([0.0, 0.0, 1.0, 1.0]),
        ] {
            assert_eq!(Option::<CaptureRegionInput>::from_request(&bad), None, "{bad}");
        }
    }
}
