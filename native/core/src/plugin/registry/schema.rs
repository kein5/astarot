//! Generate authoring references from the host's wire types and validation rules.
use super::*;
use crate::controller::messages::plan::free_graph::{PortSpec, ports_for_plugin_role};
use crate::plugin::stream::MEDIA_KINDS;
use serde_json::{Value, json};

fn ports(list: &[PortSpec]) -> Vec<Value> {
    list.iter()
        .map(|p| {
            json!({
                "id": p.id, "kind": format!("{:?}", p.kind),
                "cardinality": format!("{:?}", p.cardinality)
            })
        })
        .collect()
}

fn example(protocol: u32, kind: &str, node: &str) -> Manifest {
    serde_json::from_value(json!({
        "id":"org.example.demo", "version":"1", "license":"MIT",
        "program":"demo.exe", "os":std::env::consts::OS, "arch":std::env::consts::ARCH,
        "protocol":protocol, "kind":kind, "nodes":[{"id":"demo","name":"Demo","kind":node}]
    }))
    .unwrap()
}

fn reference() -> Value {
    let capabilities = TEXT_CAPABILITIES;
    let mut rows = vec![];
    for kind in V3_NODES
        .iter()
        .copied()
        .chain(MEDIA_KINDS.iter().map(|(k, _)| *k))
    {
        let media = super::super::stream::capability(kind).is_some();
        let mut manifest = example(3, if media { "media" } else { kind }, kind);
        // Try grants in increasing set size. Only the host decides which set suffices.
        let grants = if let Some(cap) = super::super::stream::capability(kind) {
            manifest.capabilities = vec![cap];
            manifest.check_detailed().unwrap();
            vec![cap]
        } else {
            (0..=capabilities.len())
                .flat_map(|size| {
                    (0usize..1 << capabilities.len())
                        .filter(move |bits| bits.count_ones() as usize == size)
                })
                .find_map(|bits| {
                    manifest.capabilities = capabilities
                        .iter()
                        .enumerate()
                        .filter_map(|(i, cap)| (bits & (1 << i) != 0).then_some(*cap))
                        .collect();
                    manifest
                        .check_detailed()
                        .is_ok()
                        .then(|| manifest.capabilities.clone())
                })
                .expect("no valid grants for node")
        };
        let (input, output) = ports_for_plugin_role(manifest.nodes[0].plugin_role());
        let mut versions = vec![];
        if V1_KINDS.contains(&kind) {
            versions.push(1);
        }
        if V2_KINDS.contains(&kind) {
            versions.push(2);
        }
        versions.push(3);
        rows.push(
            json!({"kind":kind,"protocols":versions,"minimumCapabilities":grants,
            "inputs":ports(input),"outputs":ports(output)}),
        );
    }
    let mut sink = example(1, "text.sink", "text.sink");
    sink.nodes.clear();
    let mut input = example(2, "text.final", "text.final");
    input.nodes[0].category = NodeCategoryTag::Input;
    let rejected = [
        sink,
        input,
        example(3, "resident", "text.final"),
        example(3, "media", "audio.tts"),
    ]
    .map(|m| {
        let reason = m.check_detailed().unwrap_err().to_string();
        let mut value = json!(m);
        value["os"] = json!("linux");
        value["arch"] = json!("x86_64");
        json!({"manifest":value,"reason":reason})
    });
    json!({"nodes":rows,"rejected":rejected})
}

#[test]
fn plugin_authoring_reference() {
    let mut schema = json!(schemars::schema_for!(Manifest));
    let reference = reference();
    let props = &mut schema["properties"];
    props["nodes"]["maxItems"] = json!(MAX_NODES);
    props["files"]["maxItems"] = json!(MAX_BUNDLED_FILES);
    props["actions"]["maxItems"] = json!(MAX_ACTIONS);
    props["capabilities"]["uniqueItems"] = json!(true);
    let mut variants = vec![
        json!({"properties":{
            "protocol":{"const":1},"kind":{"enum":V1_KINDS},"nodes":{"maxItems":0},
            "files":{"maxItems":0},"program_sha256":{"type":"null"},
            "capabilities":{"maxItems":0},"actions":{"maxItems":0}
        }}),
        json!({"required":["nodes"],"properties":{
            "protocol":{"const":2},"kind":{"enum":V2_KINDS},
            "nodes":{"minItems":1,"items":{"properties":{"kind":{"enum":V2_KINDS},"category":{"not":{"const":"input"}}}}},
            "actions":{"maxItems":0},"capabilities":{"maxItems":0}
        }}),
    ];
    let kinds: Vec<_> = V3_NODES
        .iter()
        .chain(V3_SPECIAL)
        .copied()
        .filter(|k| *k != "media")
        .collect();
    let mut rules = vec![];
    for row in reference["nodes"].as_array().unwrap() {
        let kind = row["kind"].as_str().unwrap();
        let required = row["minimumCapabilities"].as_array().unwrap();
        if let Some(cap) = super::super::stream::capability(kind) {
            variants.push(json!({"required":["nodes","capabilities"],"properties":{
                "protocol":{"const":3},"kind":{"const":"media"},
                "nodes":{"minItems":1,"maxItems":1,"items":{"properties":{"kind":{"const":kind}}}},
                "capabilities":{"contains":{"const":cap},"items":{"enum":[cap,PluginCapability::Gpu,PluginCapability::Network]}},
                "actions":{"maxItems":0},"files":{"maxItems":0}
            }}));
        } else if !required.is_empty() {
            let checks: Vec<_> = required
                .iter()
                .map(|cap| json!({"contains":{"const":cap}}))
                .collect();
            rules.push(json!({"if":{"properties":{"nodes":{"contains":{"properties":{"kind":{"const":kind}}}}}},
            "then":{"required":["capabilities"],"properties":{"capabilities":{"allOf":checks}}}}));
        }
    }
    rules.push(json!({"if":{"properties":{"kind":{"const":"resident"}}},
        "then":{"required":["capabilities"],"properties":{"capabilities":{"contains":{"const":PluginCapability::Resident}}}}}));
    rules.push(json!({"if":{"required":["actions"],"properties":{"actions":{"minItems":1}}},
        "then":{"required":["capabilities"],"properties":{"capabilities":{"allOf":[{"contains":{"const":PluginCapability::Resident}},{"contains":{"const":PluginCapability::Actions}}]}}}}));
    variants.push(json!({"required":["nodes"],"properties":{
        "protocol":{"const":3},"kind":{"enum":kinds},
        "nodes":{"minItems":1,"items":{"properties":{"kind":{"enum":V3_NODES}}}},
        "capabilities":{"items":{"enum":TEXT_CAPABILITIES}}
    },"allOf":rules}));
    schema["oneOf"] = json!(variants);
    for (file, value) in [
        ("../../docs/internals/plugin.schema.json", schema),
        ("../../docs/internals/plugin-compatibility.json", reference),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
        let output = format!("{}\n", serde_json::to_string_pretty(&value).unwrap());
        if std::env::var_os("UPDATE_PLUGIN_REFERENCE").is_some() {
            fs::write(&path, &output).unwrap();
        }
        assert_eq!(
            fs::read_to_string(&path).unwrap().replace("\r\n", "\n"),
            output,
            "regenerate {file} with UPDATE_PLUGIN_REFERENCE=1"
        );
    }
}
