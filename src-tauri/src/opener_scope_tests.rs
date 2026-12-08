//! Which URLs the app may open in the user's browser (second security audit SEC-02).
//!
//! Capabilities are combined per window, so one broad grant such as `opener:default` would undo
//! the list in vrct_capability.json. Only the main window and the settings window (#1236) may open
//! URLs, and only those the list allows. The opener plugin matches the scope with `glob::Pattern::matches`, denials first
//! (tauri-plugin-opener 2.7.2, src/scope.rs); these tests use the same matcher.
use serde_json::Value;

const CAPABILITIES: [(&str, &str); 8] = [
    ("default.json", include_str!("../capabilities/default.json")),
    ("settings-window.json", include_str!("../capabilities/settings-window.json")),
    ("vrct_capability.json", include_str!("../capabilities/vrct_capability.json")),
    ("quick-chat.json", include_str!("../capabilities/quick-chat.json")),
    ("caption-overlay.json", include_str!("../capabilities/caption-overlay.json")),
    ("vr-panel.json", include_str!("../capabilities/vr-panel.json")),
    ("companion.json", include_str!("../capabilities/companion.json")),
    ("avatar-overlay.json", include_str!("../capabilities/avatar-overlay.json")),
];

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn identifier(permission: &Value) -> &str {
    permission.as_str().or_else(|| permission["identifier"].as_str()).unwrap()
}

fn patterns(entry: &Value, key: &str) -> Vec<glob::Pattern> {
    entry[key].as_array().map_or(vec![], |items| {
        items.iter().map(|item| glob::Pattern::new(item["url"].as_str().unwrap()).unwrap()).collect()
    })
}

fn scope() -> (Vec<glob::Pattern>, Vec<glob::Pattern>) {
    let capability = parse(CAPABILITIES[2].1);
    let entry = capability["permissions"].as_array().unwrap().iter()
        .find(|permission| identifier(permission) == "opener:allow-open-url").expect("the URL scope");
    (patterns(entry, "allow"), patterns(entry, "deny"))
}

fn allowed(url: &str) -> bool {
    let (allow, deny) = scope();
    !deny.iter().any(|pattern| pattern.matches(url)) && allow.iter().any(|pattern| pattern.matches(url))
}

#[test]
fn only_the_main_and_settings_windows_may_open_urls_and_only_through_the_list() {
    // Every file in the folder is checked (a new one must be added to CAPABILITIES).
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    let files = std::fs::read_dir(folder).unwrap().filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "json")).count();
    assert_eq!(files, CAPABILITIES.len());
    for (name, text) in CAPABILITIES {
        let capability = parse(text);
        let windows: Vec<&str> = capability["windows"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect();
        for permission in capability["permissions"].as_array().unwrap() {
            let id = identifier(permission);
            if !id.starts_with("opener:") {
                continue;
            }
            assert_eq!(id, "opener:allow-open-url", "{name}: {id} grants more than the listed URLs");
            // The settings pages' links open from the settings window since #1236.
            assert_eq!(windows, ["main", "settings"], "{name}: only the main and settings windows open links");
            assert!(permission["allow"].as_array().is_some_and(|list| !list.is_empty()), "{name}: no URL list");
        }
    }
}

#[test]
fn every_capability_file_is_enabled() {
    // A non-empty list in tauri.conf.json enables only the capabilities it names: a file left out
    // grants its windows nothing (Issue #421, the VR panel could not listen for the pointer).
    let config = parse(include_str!("../tauri.conf.json"));
    let mut enabled: Vec<&str> = config["app"]["security"]["capabilities"].as_array().unwrap().iter()
        .map(|name| name.as_str().unwrap()).collect();
    let mut files: Vec<String> = CAPABILITIES.iter()
        .map(|(_, text)| parse(text)["identifier"].as_str().unwrap().to_owned()).collect();
    enabled.sort_unstable();
    files.sort_unstable();
    assert_eq!(enabled, files);
}

#[test]
fn the_links_the_app_shows_can_be_opened() {
    for url in [
        "https://kein5.github.io/astarot/en/guide/first-setup",
        "https://kein5.github.io/astarot/ja/guide/custom-models#seed-vc",
        "https://github.com/kein5/astarot",
        "https://github.com/kein5/astarot/releases",
        "https://github.com/kein5/astarot/blob/main/NOTICE.md",
        "https://discord.gg/2kd3MSTnbE",
        "https://misyaguziya.github.io/VRCT-Docs/",
        "https://misyaguziya.github.io/VRCT-Docs/ja",
        // The original VRCT's repository; its developers' own pages are no longer linked (#1224).
        "https://github.com/misyaguziya/VRCT",
        "https://www.deepl.com/ja/your-account/keys",
        "https://console.deepgram.com/",
        // The key pages of the official translation APIs (#277).
        "https://console.cloud.google.com/apis/credentials",
        "https://www.ncloud.com/product/aiService/papagoTranslation",
        "https://huggingface.co/facebook/m2m100_418M",
        "https://huggingface.co/sakasegawa/silero-vad-GGUF/blob/0123abc/LICENSE",
        "https://huggingface.co/Plachta/Seed-VC/tree/main?x=1",
        "https://creativecommons.org/licenses/by-nc/4.0/",
        "https://www.apache.org/licenses/LICENSE-2.0",
        "https://github.com/RVC-Project/Retrieval-based-Voice-Conversion-WebUI/blob/81eed5e8/LICENSE",
        "https://github.com/pytorch/pytorch/blob/main/LICENSE",
        "https://docs.nvidia.com/cuda/eula/index.html",
        "https://github.com/microsoft/onnxruntime/blob/v1.31.0/LICENSE",
        // ONNX Runtime's license on the NuGet packages the voice changer runtime setup fetches.
        "https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime/1.31.0/License",
        "https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime.Gpu.Windows/1.31.0/License",
        "https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime.Gpu.Linux/1.31.0/License",
        // The licenses of the DirectML runtime's two packages, as its setup's review lists them.
        "https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime.DirectML/1.24.4/License",
        "https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4/License",
        "https://docs.nvidia.com/deeplearning/cudnn/backend/latest/reference/eula.html",
        // The licenses of llama.cpp's server for the translation LLMs (ADR-015).
        "https://github.com/ggml-org/llama.cpp/blob/b12125/LICENSE",
        "https://github.com/llvm/llvm-project/blob/llvmorg-20.1.8/openmp/LICENSE.TXT",
        // In-app VOICEVOX (ADR-019): the licenses and terms of its runtime and voice models, and
        // each character's own terms page.
        "https://github.com/VOICEVOX/voicevox_core/blob/0.17.1/LICENSE",
        "https://github.com/VOICEVOX/onnxruntime-builder/releases/tag/voicevox_onnxruntime-1.17.3",
        "https://github.com/VOICEVOX/voicevox_vvm/blob/2c47eb0db00acf5a6dbcc3a6e887d726f9b04d5d/TERMS.txt",
        "https://github.com/VOICEVOX/voicevox_vvm/releases/tag/0.17.1",
        "https://github.com/r9y9/open_jtalk/blob/v1.11.1/src/mecab-naist-jdic/COPYING",
        "https://zunko.jp/con_ongen_kiyaku.html",
        "https://tsumugi-official.studio.site/rule",
        "https://amehau.com/?page_id=225",
        // The terms pages of the characters whose use TERMS.txt limits, and of the others in
        // their packs, as TERMS.txt writes them (Issue #1747).
        "https://voiceseven.com/#j0200",
        "https://ついなちゃん.com/voicevox_terms/",
        "https://www.virvoxproject.com/voicevoxの利用規約",
        "https://vtubermochio.wixsite.com/mochizora/利用規約",
        "https://316soramegu.wixsite.com/sayo-official/guideline",
        "https://blog.nicovideo.jp/niconews/224589.html",
        "https://zonko.zone-energy.jp/guideline",
        "https://u-stella.co.jp/voicevox-ure-chan-tucumo-terms-of-use/",
        // The terms pages of the characters under the standard terms (decision ★1 (a) of PR #1778).
        "https://meimeihimari.wixsite.com/himari/terms-of-use",
        "https://www.canon-voice.com/terms/",
        "https://frontier.creatia.cc/fanclubs/413/posts/4507",
        "https://web.archive.org/web/20250116120251/https://www.whitecul.com/guideline",
        "https://docs.google.com/presentation/d/1AcD8zXkfzKFf2ertHwWRwJuQXjNnijMxhz7AJzEkaI4",
        "https://voicevox35miko.studio.site/rule",
        "https://www.krnr.top/rules",
        "https://commons.nicovideo.jp/material/nc296132",
        "https://nanahira.jp/haruka_nana/guideline.html",
        "https://nekotukarb.wixsite.com/nekonohako/利用規約",
        "https://aivoice.jp/character/maron/",
        "https://www.infiniteloop.co.jp/special/iltan/terms/",
        "https://100hanamaru.wixsite.com/manbetsu-hanamaru/rule",
        "https://commons.nicovideo.jp/works/nc315435",
        "https://litmus9.com/voicebank",
        "https://yogataritobari.studio.site/#rules",
        "https://satoishiyuka.wixsite.com/satoishi/kiyaku",
        "https://vv-cobaco.com/terms",
        // The virtual cable's download page in the virtual microphone guide (#321).
        "https://vb-audio.com/Cable/",
        // The GPU report's new issue, with the report filled in (#288).
        "https://github.com/kein5/astarot/issues/new?template=gpu_report.yml&title=GPU%20report%3A%20AMD%20Radeon&report=%7B%0A%20%20%22schema%22%3A%201%0A%7D",
    ] {
        assert!(allowed(url), "{url} should open");
    }
}

#[test]
fn other_urls_and_other_schemes_are_refused() {
    for url in [
        "https://example.com/",
        "http://github.com/kein5/astarot",
        "https://github.com/someone/else",
        "https://github.com/kein5/other-repository",
        "https://github.com/kein5/astarot/../../someone/else",
        "https://github.com/kein5/astarot/%2e%2e/%2E%2E/someone/else",
        "https://github.com/kein5/astarot/..",
        "https://github.com/kein5/astarot\\..\\..\\someone",
        "https://github.com/kein5/astarot/%5c..",
        "https://huggingface.co.example.com/",
        "https://www.nuget.org/packages/Someone.Else/1.0.0/License",
        "https://github.com/llvm/llvm-project/blob/main/README.md",
        "https://github.com/ggml-org/other",
        "https://vb-audio.com/Cable/../../other",
        "https://vb-audio.com/Voicemeeter/",
        // Only the terms pages themselves of the VOICEVOX characters.
        "https://voiceseven.com/other",
        "https://www.virvoxproject.com/voicevoxの利用規約/../../other",
        "https://ついなちゃん.com/mail/",
        "https://www.canon-voice.com/other",
        "https://commons.nicovideo.jp/material/nc000001",
        "https://docs.google.com/presentation/d/someone-else",
        "https://web.archive.org/web/20250116120251/https://example.com/",
        "https://huggingface.co@example.com/",
        "https://twitter.com/someone_else",
        // The original VRCT's developers' pages, which About no longer links to (#1097, #1224).
        "https://github.com/misyaguziya",
        "https://github.com/misyaguziya/other",
        "https://twitter.com/misya_ai",
        "https://twitter.com/Shiina_12siy",
        "https://discord.gg/other-invite",
        "https://creativecommons.org/licenses/by/4.0/../../",
        "file:///C:/Windows/System32/calc.exe",
        "mailto:someone@example.com",
        "tel:+810000000000",
        "ms-settings:privacy",
        "javascript:alert(1)",
    ] {
        assert!(!allowed(url), "{url} should be refused");
    }
}
