//! Agent-launched stdio adapter. Only the adapter chooses the live request.
use astarot_core::controller::{
    live::{
        LiveRequest, MAX_LIVE_FRAME_BYTES,
        transport::{LiveClient, read_ndjson_line, write_ndjson_line},
    },
    messages::plan::graph::PlanError,
};
use serde_json::{Value, json};
use std::{io, path::Path};

const VERSION: &str = "2025-11-25";
const ACTIVITY: &str = "astarot_pipeline_activity";
const READINESS: &str = "astarot_pipeline_readiness";
const MAX_REQUEST_ID_BYTES: usize = 1024;

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    New,
    Negotiated,
    Ready,
}

pub(super) fn serve(directory: &Path) -> Result<(), PlanError> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut phase = Phase::New;
    while let Some(line) = read_ndjson_line(&mut input, MAX_LIVE_FRAME_BYTES)? {
        let reply = match serde_json::from_str(&line) {
            Ok(message) => handle(&mut phase, message, || {
                LiveClient::connect(directory)?.request(LiveRequest::Status)
            }),
            Err(_) => Some(error(Value::Null, -32700, "Parse error")),
        };
        if let Some(reply) = reply {
            write_ndjson_line(&mut output, &reply)?;
        }
    }
    Ok(())
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn tool(name: &str, description: &str) -> Value {
    json!({
        "name":name, "description":description,
        "inputSchema":{"type":"object","properties":{},"additionalProperties":false},
        "annotations":{"readOnlyHint":true,"openWorldHint":false}
    })
}

// Rebuild the result from booleans. Status also includes workflow names and route details.
fn project(status: &Value, readiness: bool) -> Option<Value> {
    let flag = |active: &str, feature: &str| {
        if readiness {
            status["featureReadiness"][feature]["ready"].as_bool()
        } else {
            status["features"][active].as_bool()
        }
    };
    Some(json!({
        "tts":flag("tts","tts")?, "rvc":flag("rvc","rvc")?,
        "asrMic":flag("mic","transcription_send")?,
        "asrListening":flag("listening","transcription_receive")?,
        "translation":flag("translation","translation")?
    }))
}

fn handle(
    phase: &mut Phase,
    msg: Value,
    status: impl FnOnce() -> Result<Value, PlanError>,
) -> Option<Value> {
    let invalid = || Some(error(Value::Null, -32600, "Invalid Request"));
    let Some(method) = msg["method"].as_str() else {
        return invalid();
    };
    if msg["jsonrpc"] != "2.0" {
        return invalid();
    }
    let Some(id) = msg.get("id") else {
        if method == "notifications/initialized"
            && *phase == Phase::Negotiated
            && msg.get("params").is_none_or(Value::is_object)
        {
            *phase = Phase::Ready;
        }
        return None;
    };
    if !(id.as_str().is_some_and(|s| s.len() <= MAX_REQUEST_ID_BYTES) || id.is_i64() || id.is_u64())
    {
        return invalid();
    }
    let params = &msg["params"];
    let bad_params = || Some(error(id.clone(), -32602, "Invalid params"));
    if msg.get("params").is_some() && !params.is_object() {
        return bad_params();
    }
    let result = match method {
        "ping" => json!({}),
        "initialize" if *phase == Phase::New => {
            if !params["protocolVersion"].is_string()
                || !params["capabilities"].is_object()
                || !params["clientInfo"]["name"].is_string()
                || !params["clientInfo"]["version"].is_string()
            {
                return bad_params();
            }
            *phase = Phase::Negotiated;
            json!({"protocolVersion":VERSION,"capabilities":{"tools":{}},
                "serverInfo":{"name":"astarot-cli","version":env!("CARGO_PKG_VERSION")}})
        }
        "initialize" => return Some(error(id.clone(), -32600, "Invalid Request")),
        _ if *phase != Phase::Ready => return Some(error(id.clone(), -32002, "Not initialized")),
        "tools/list" => json!({"tools":[
            tool(ACTIVITY,"Which ASTAROT pipelines are active, including microphone and listening ASR separately."),
            tool(READINESS,"Which ASTAROT pipelines meet the static conditions to start.")
        ]}),
        "tools/call" => {
            let readiness = match params["name"].as_str() {
                Some(ACTIVITY) => false,
                Some(READINESS) => true,
                _ => return bad_params(),
            };
            if let Some(args) = params.get("arguments")
                && !args.as_object().is_some_and(|map| map.is_empty())
            {
                return bad_params();
            }
            match status().ok().and_then(|s| project(&s, readiness)) {
                Some(flags) => {
                    json!({"content":[{"type":"text","text":flags.to_string()}],"structuredContent":flags})
                }
                None => {
                    json!({"isError":true,"content":[{"type":"text","text":"ASTAROT status unavailable"}]})
                }
            }
        }
        _ => return Some(error(id.clone(), -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_initialize_preserves_valid_request_ids() {
        let mut phase = Phase::Ready;
        for id in [json!(2), json!("retry"), json!(false)] {
            let request = json!({"jsonrpc":"2.0","id":id,"method":"initialize","params":{
                "protocolVersion":VERSION,"capabilities":{},"clientInfo":{"name":"test","version":"1"}
            }});
            let reply = handle(&mut phase, request, || panic!()).unwrap();
            assert_eq!(reply["error"]["code"], -32600);
            assert_eq!(reply["id"], if id.is_boolean() { Value::Null } else { id });
            assert!(phase == Phase::Ready);
        }
    }

    #[test]
    fn only_initialized_requests_reach_status() {
        let call = json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":ACTIVITY}});
        for mut phase in [Phase::New, Phase::Negotiated] {
            let reply = handle(&mut phase, call.clone(), || panic!()).unwrap();
            assert_eq!(reply["error"]["code"], -32002);
        }
        let mut phase = Phase::Ready;
        let mut notification = call.clone();
        notification.as_object_mut().unwrap().remove("id");
        assert!(handle(&mut phase, notification, || panic!()).is_none());
        let reply = handle(&mut phase, call, || {
            Ok(json!({"features":{"tts":"secret"}}))
        })
        .unwrap();
        assert_eq!(reply["result"]["isError"], true);
        assert!(!reply.to_string().contains("secret"));
    }

    #[test]
    fn initialized_notification_requires_object_params_when_present() {
        let mut phase = Phase::Negotiated;
        for bad in [
            json!([1]),
            json!("bad"),
            json!(123),
            json!(true),
            json!(null),
        ] {
            let notification = json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized",
                "params": bad
            });
            assert!(handle(&mut phase, notification, || panic!()).is_none());
            assert!(phase == Phase::Negotiated);
            let list = json!({"jsonrpc":"2.0","id":1,"method":"tools/list"});
            let reply = handle(&mut phase, list, || panic!()).unwrap();
            assert_eq!(reply["error"]["code"], -32002);
        }
        let valid = json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized",
            "params": {}
        });
        assert!(handle(&mut phase, valid, || panic!()).is_none());
        assert!(phase == Phase::Ready);
    }

    #[test]
    fn oversized_string_id_returns_invalid_request_with_null_id() {
        let mut phase = Phase::Ready;
        let long_id = "a".repeat(MAX_REQUEST_ID_BYTES + 1);
        let request = json!({"jsonrpc":"2.0","id":long_id,"method":"unknown/method"});
        let reply = handle(&mut phase, request, || panic!()).unwrap();
        assert_eq!(reply["id"], Value::Null);
        assert_eq!(reply["error"]["code"], -32600);
    }
}
