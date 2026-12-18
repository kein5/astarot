//! A session-only branch. A saved plan, import or provider event cannot supply consent.
//! Each selected purpose has a device. Only the device determines who hears it.
use crate::errors::UiErrorCode;
use astarot_audio_routing::{graph, naming};
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::controller) struct Conversation {
    // None disables a purpose. An empty device selects the guarded system output.
    pub game: Option<String>,
    pub stream: Option<String>,
    #[serde(default)]
    confirmed: Vec<String>,
    pub epoch: u64,
    #[serde(default)]
    pub microphone: Option<(String, String)>,
    #[serde(default)]
    bindings: Vec<Binding>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    system: bool,
    identity: (u32, u64),
}

/// Use the same classification in the picker, the session and the playback worker.
pub fn shared_device(id: &str, local: &[String]) -> bool {
    // A retired PipeWire route can still carry answers to others. Include it for
    // consent only, without claiming or managing old nodes again (ADR-014).
    !id.is_empty() && (astarot_app_identity::audio_route::is_route_name_with(id, true)
        || naming::is_virtual_cable(id) || !local.iter().any(|name| name == id))
}

pub fn selectable(id: &str) -> bool {
    id.len() <= 1024 && !id.chars().any(char::is_control) && (!graph::is_own_name(id) || id == graph::TTS_SINK)
}

pub(in crate::controller) fn local_outputs(data: &[Value]) -> Vec<String> {
    graph::nodes(data)
        .filter_map(graph::node_name)
        .filter_map(|name| graph::local_playback(data, name).map(|e| e.name))
        .collect()
}

impl Conversation {
    pub(in crate::controller) fn devices(&self) -> impl Iterator<Item = &str> {
        self.game.iter().chain(&self.stream).map(String::as_str)
    }

    pub(in crate::controller) fn identity(&self, index: usize) -> Option<(u32, u64)> {
        self.bindings.get(index).map(|b| b.identity)
    }

    pub(in crate::controller) fn check_graph(&self, data: &[Value]) -> Result<(), UiErrorCode> {
        if self.bindings.len() != self.devices().count() {
            return Err(UiErrorCode::TalkOutputConsentRequired);
        }
        for (name, binding) in self.devices().zip(&self.bindings) {
            let endpoint = graph::endpoint(data, name, "Audio/Sink").map_err(|_| UiErrorCode::TalkOutputInvalid)?;
            if (binding.system && graph::current_sink(data).as_deref() != Some(name))
                || binding.identity != (endpoint.cookie, endpoint.serial)
            {
                return Err(UiErrorCode::TalkOutputConsentRequired);
            }
        }
        Ok(())
    }

    pub(in crate::controller) fn shared(&self) -> bool {
        !self.confirmed.is_empty()
    }

    pub(in crate::controller) fn shares(&self, id: &str) -> bool {
        self.confirmed.iter().any(|name| name == id)
    }

    pub(in crate::controller) fn resolve(data: &Value, epoch: u64, local: &[String]) -> Result<Option<Self>, UiErrorCode> {
        let Some(value) = data["consent"].get("answers") else {
            return Ok(None);
        };
        let plan: Self = serde_json::from_value(value.clone()).map_err(|_| UiErrorCode::TalkOutputInvalid)?;
        if plan.devices().next().is_none() || !plan.devices().all(selectable) {
            return Err(UiErrorCode::TalkOutputInvalid);
        }
        // Bind consent to each shared device. A local choice never authorizes a redirect.
        if plan.epoch != epoch
            || plan
                .devices()
                .filter(|id| shared_device(id, local))
                .ne(plan.confirmed.iter().map(String::as_str))
        {
            return Err(UiErrorCode::TalkOutputConsentRequired);
        }
        Ok(Some(plan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn both_selected_nodes_must_still_match_and_only_system_choices_follow_the_default() {
        let mut data = vec![
            json!({"type":graph::CORE,"info":{"cookie":42}}),
            json!({"type":graph::METADATA,"props":{"metadata.name":"default"},
                "metadata":[{"subject":0,"key":"default.audio.sink","value":{"name":"B"}}]}),
            json!({"type":graph::NODE,"info":{"props":{"node.name":"A","media.class":"Audio/Sink","object.serial":1}}}),
            json!({"type":graph::NODE,"info":{"props":{"node.name":"B","media.class":"Audio/Sink","object.serial":2}}}),
        ];
        let mut plan: Conversation = serde_json::from_value(json!({
            "game":"A", "stream":"B", "epoch":0, "confirmed":["A","B"],
            "bindings":[{"system":false,"identity":[42,1]}, {"system":true,"identity":[42,2]}]
        })).unwrap();
        plan.check_graph(&data).unwrap();
        data[1]["metadata"][0]["value"]["name"] = json!("A");
        assert!(plan.check_graph(&data).is_err());
        plan.bindings[1].system = false;
        plan.check_graph(&data).unwrap();
        for index in [2, 3] {
            let mut replaced = data.clone();
            replaced[index]["info"]["props"]["object.serial"] = json!(9);
            assert!(plan.check_graph(&replaced).is_err());
        }
        let mut restarted = data.clone();
        restarted[0]["info"]["cookie"] = json!(43);
        assert!(plan.check_graph(&restarted).is_err());
        assert!(plan.check_graph(&data[..3]).is_err());
        plan.bindings.pop();
        assert!(plan.check_graph(&data).is_err());
    }

    #[test]
    fn unverified_outputs_require_confirmation_even_without_a_driver_suffix() {
        let wasapi = naming::output_identity("Windows WASAPI", "VB-Audio Virtual Cable");
        for id in ["VB-Audio-Virtual-Cable", "Unknown device", &wasapi] {
            let mut request = json!({"consent":{"answers":{"epoch":1, "game":id}}});
            assert!(matches!(Conversation::resolve(&request, 1, &[]), Err(UiErrorCode::TalkOutputConsentRequired)));
            request["consent"]["answers"]["confirmed"] = json!([id]);
            assert!(Conversation::resolve(&request, 1, &[]).unwrap().unwrap().shares(id));
        }
    }

    #[test]
    fn retired_routes_require_consent_to_that_exact_output() {
        for id in ["vrct.managed.mix", "vrct.managed.tts"] {
            let mut request = json!({"consent":{"answers":{"epoch":1, "game":id}}});
            for confirmed in [json!([]), json!(["astarot.managed.tts"])] {
                request["consent"]["answers"]["confirmed"] = confirmed;
                assert!(matches!(Conversation::resolve(&request, 1, &["Speakers".into()]), Err(UiErrorCode::TalkOutputConsentRequired)));
            }
            request["consent"]["answers"]["confirmed"] = json!([id]);
            assert!(Conversation::resolve(&request, 1, &["Speakers".into()]).unwrap().unwrap().shared());
        }
    }

    #[test]
    fn consent_follows_the_device_even_when_the_purposes_are_reversed() {
        let cable = naming::output_identity("Windows WASAPI", "CABLE Input (VB-Audio Virtual Cable)");
        for (game, stream) in [(&*cable, "Speakers"), ("Speakers", &*cable)] {
            let mut request = json!({"consent":{"answers":{"epoch":1, "game":game, "stream":stream}}});
            for confirmed in [json!([]), json!(["astarot.managed.tts"]), json!(["Speakers"])] {
                request["consent"]["answers"]["confirmed"] = confirmed;
                assert!(matches!(
                    Conversation::resolve(&request, 1, &["Speakers".into()]),
                    Err(UiErrorCode::TalkOutputConsentRequired)
                ));
            }
            request["consent"]["answers"]["confirmed"] = json!([cable]);
            assert!(Conversation::resolve(&request, 1, &["Speakers".into()]).unwrap().unwrap().shared());
        }
        assert!(
            Conversation::resolve(&json!({"consent":{"answers":{"epoch":1,"game":"","stream":"Speakers"}}}), 1, &["Speakers".into()])
                .unwrap()
                .is_some_and(|p| !p.shared())
        );
        for device in ["astarot.managed.mix", "astarot.managed.vc", "astarot.managed.tts\n"] {
            assert!(!selectable(device));
        }
    }
}
