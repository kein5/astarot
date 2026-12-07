import assert from "node:assert/strict";
import { test } from "vitest";
import { readFileSync } from "node:fs";

const locale = (language: string) => readFileSync(new URL(`../../../locales/${language}.yml`, import.meta.url), "utf8");
// The Japanese text of the CPUI screens (the `cpui` group) was moved out of their code word for
// word, so it still says バックエンド and ON, and puts spaces around Latin words. The rules for
// Japanese below leave that group out until its wording is made one with the Tauri UI's; the
// English of the group is new and is held to every rule.
const withoutCpuiJapanese = (language: string) =>
    language === "ja" ? locale(language).replace(/^cpui:\n(?:(?:[ #].*)?\n)*/m, "") : locale(language);

// #437: the UI speaks to the user about their own PC ("お使いのPC", "your PC"), or leaves
// the PC out where it adds nothing. "This PC" reads as the developer's machine.
// #437: English headings and labels are in sentence case: only the first word, names and
// acronyms start with a capital. A label with two or more other capitalized words is Title Case.
const NAMES = new Set(`VRChat VRC ASTAROT OSC OSCQuery OBS Browser Source TTS RVC ASR OCR VR UI API URL IP IPv4 LAN
    GPU CPU CUDA Windows Linux PipeWire Whisper DeepL Google Cloud Papago Plamo Gemini OpenAI OpenAI-compatible Groq
    OpenRouter LM Studio Ollama LLM CTranslate2 WebSocket VAD Enter Esc Shift Speech Text Voice Chat Quick Local
    Japanese English Chinese Latin Hiragana Qwen3-TTS AI ID GiB Push-To-Talk`.split(/\s+/));
test("#437: English labels and headings are in sentence case", () => {
    const labels = locale("en").split("\n")
        .map(line => /^\s*(label|section_label\w*|title\w*): "([^"]{1,60})"$/.exec(line))
        .filter(match => match !== null).map(match => match[2]);
    const titleCase = labels.filter(value => {
        const words = value.match(/[A-Za-z][\w'-]*/g) ?? [];
        return words.slice(1).filter(word => /^[A-Z]/.test(word) && !NAMES.has(word) && word !== word.toUpperCase()).length >= 2;
    });
    assert.deepEqual(titleCase, []);
});

test("#437: user-facing strings do not say this PC", () => {
    for (const [language, phrase] of [["ja", /この\s*(PC|パソコン|コンピューター)/], ["en", /\bthis (PC|computer|machine)\b/i]] as const) {
        const lines = locale(language).split("\n").filter(line => phrase.test(line));
        assert.deepEqual(lines, [], language);
    }
});

// #461: the user meets "ASTAROTの処理部分" / "the ASTAROT engine", not the developers' word.
// The credits say what each developer worked on, so they may keep it.
test("#461: user-facing strings do not say backend", () => {
    for (const [language, word] of [["ja", /バックエンド/], ["en", /\bback-?end\b/i]] as const) {
        const lines = withoutCpuiJapanese(language).split("\n").filter(line => !line.trim().startsWith("#") && !/^\s*dev_\w+:/.test(line))
            // Keys may name the backend; only the text after the key counts.
            .filter(line => word.test(line.split('"').slice(1).join('"')));
        assert.deepEqual(lines, [], language);
    }
});

test("#472: Japanese strings write メモリ, not メモリー", () => {
    assert.deepEqual(locale("ja").split("\n").filter(line => line.includes("メモリー")), []);
});

// #477: the app is called ASTAROT. Only the line that explains the old name may say VRCT-VOX.
test("#477: user-facing strings use ASTAROT, not the old name", () => {
    for (const language of ["ja", "en"]) {
        const lines = locale(language).split("\n").filter(line => line.includes("VRCT-VOX") && !/^\s*fork_notice:/.test(line));
        assert.deepEqual(lines, [], language);
    }
});

// #476: Japanese says オン／オフ, and puts no space between Japanese and a Latin word.
test("#476: Japanese strings say オン／オフ, not ON／OFF", () => {
    assert.deepEqual(withoutCpuiJapanese("ja").split("\n").filter(line => /(^|[^A-Za-z])(ON|OFF)([^A-Za-z]|$)/.test(line.split('"').slice(1).join('"'))), []);
});

test("#476: Japanese strings put no space between Japanese and a Latin word", () => {
    const jp = "[\\u3040-\\u30ff\\u4e00-\\u9fff]";
    const units = new Set(["ms", "Hz", "GB", "GiB", "MB"]);
    const spaced = new RegExp(`([A-Za-z][\\w.-]*) (?=${jp})|${jp} ([A-Za-z][\\w.-]*)`, "g");
    const lines = withoutCpuiJapanese("ja").split("\n").filter(line => !line.trim().startsWith("#") && line.includes('"')).filter(line => {
        // A VOICEVOX credit is written exactly as the voice's terms write it, such as
        // VOICEVOX:もち子(cv 明日葉よもぎ) (ADR-019, Issue #1747).
        const value = line.split('"').slice(1).join('"').replace(/VOICEVOX:[^、。"]*/g, "");
        // A URL or an English sentence keeps its spaces.
        if (/https?:\/\/|[A-Za-z]+\. /.test(value)) return false;
        return [...value.matchAll(spaced)].some(match => !units.has(match[1] ?? match[2]));
    });
    assert.deepEqual(lines, []);
});

// #1519: one name for each thing, on the screens, in the settings search and in the menus. The
// microphone and the speaker are the devices; "Mic input" and "Listening" are what is captioned,
// as the main switches name them, and the settings of each source start with that name; the
// captions are captions in English, as 字幕 in Japanese; a settings page's first heading is the
// page's name; the tray menu opens the settings with the control panel's words.
test("#1519: one name each for the microphone, the captioned sources, the captions and the settings", async () => {
    const { localeAt, readLocale } = await import("../../logics/test/locales.ts");
    const en = readLocale("en"), ja = readLocale("ja");
    const text = (locale: typeof en, key: string) => {
        const value = localeAt(locale, key);
        assert.equal(typeof value, "string", key);
        return String(value);
    };
    // English values say "caption", never "subtitle" (keys may keep their names).
    const values = locale("en").split("\n").map(line => /^\s*[\w-]+:\s*"(.*)"\s*$/.exec(line)?.[1] ?? "");
    assert.deepEqual(values.filter(value => /subtitle/i.test(value)), []);
    // The devices.
    for (const key of ["config_page.device.section_label_mic", "config_page.device.mic_host_device.label", "realtime.mic_input"])
        assert.match(text(en, key), /^Microphone\b/, key);
    assert.doesNotMatch(text(en, "config_page.device.mic_dynamic_energy_threshold.label"), /\bMic\b/);
    // What is captioned: the main switches' names.
    const micInput = text(en, "main_page.transcription_send"), listening = text(en, "main_page.transcription_receive");
    for (const key of ["config_page.transcription.section_label_mic", "config_page.transcription.mic_record_timeout.label",
        "config_page.transcription.mic_phrase_timeout.label", "config_page.transcription.mic_max_phrase.label", "config_page.transcription.mic_word_filter.label",
        "config_page.transcription.whisper_filter.mic_avg_logprob.label", "config_page.transcription.whisper_filter.mic_no_speech_prob.label",
        "realtime.mic", "realtime.mic_language"])
        assert.ok(text(en, key).startsWith(micInput), key);
    for (const key of ["config_page.transcription.section_label_speaker", "config_page.transcription.speaker_record_timeout.label",
        "config_page.transcription.speaker_phrase_timeout.label", "config_page.transcription.speaker_max_phrase.label", "realtime.speaker"])
        assert.ok(text(en, key).startsWith(listening), key);
    assert.ok(text(ja, "config_page.transcription.section_label_mic").startsWith(text(ja, "main_page.transcription_send")));
    // Speech recognition, as the page is named.
    assert.match(text(en, "config_page.transcription.section_label_transcription_engines"), /^Speech recognition\b/);
    // The Appearance page's first heading is its name, in both languages.
    for (const locale of [en, ja])
        assert.equal(text(locale, "config_page.appearance.section_label_display"), text(locale, "config_page.side_menu_labels.appearance"));
    // The tray menu and the control panel open the settings with the same words.
    for (const locale of [en, ja]) assert.equal(text(locale, "companion.menu_settings"), text(locale, "companion.open_settings"));
});
