// Checks that the built user guide can be searched by words in the middle of a Japanese sentence,
// and by English words: loads each language's search index as the browser does and searches it
// with Rspress's own search code (its LocalProvider), not a copy of it.
//
//   node tools/check_site_search.mjs site/dist
//
// The provider imports the browser runtime only for the index's file name; a module hook gives it
// an empty stand-in, and the index is handed to it from the built site.
// Exits 1 and names the word when a search finds nothing, or the page it should have found.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { registerHooks } from "node:module";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const root = resolve(import.meta.dirname, "..");
const dist = resolve(process.argv[2] ?? join(root, "site/dist"));
const provider = join(
    root,
    "site/node_modules/@rspress/core/dist/theme/components/Search/logic/providers/LocalProvider.js",
);

registerHooks({
    resolve(specifier, context, nextResolve) {
        if (specifier === "@rspress/core/runtime") {
            return { url: "data:text/javascript,export const searchIndexHash = {}", shortCircuit: true };
        }
        return nextResolve(specifier, context);
    },
});
globalThis.__WEBPACK_PUBLIC_PATH__ = "/";
const { LocalProvider } = await import(pathToFileURL(provider));

// Each query and its expected page. For log messages, also check the full text
// because the search provider can match individual words elsewhere on the page.
const WORDS = {
    ja: [
        ["VB-CABLE", "/ja/guide/windows-audio"],
        ["DeepL", "/ja/features/translation"],
        ["Ctrl+Shift+Q", "/ja/features/quick-chat"],
        ["mDNS", "/ja/guide/troubleshooting"],
        ["PipeWire", "/ja/guide/linux-audio"],
        ["OSCQuery", "/ja/guide/troubleshooting"],
        ["読み上げ", "/ja/features/tts"],
        ["利用状況", "/ja/guide/privacy"],
        ["GGUF", "/ja/features/tts"],
        ["VOICEVOX", "/ja/features/tts"],
        ["仮想マイク", "/ja/guide/windows-audio"],
        ["127.0.0.1:9000", "/ja/guide/first-setup"],
        ["ボイスチェンジャー", "/ja/features/voice-conversion"],
        [".pth", "/ja/guide/custom-models"],
        ["自分のモデル", "/ja/guide/custom-models"],
        ["2231", "/ja/features/integrations"],
        ["2232", "/ja/features/integrations"],
        ["証明書", "/ja/features/integrations"],
        ["OCR", "/ja/features/chat-reading"],
        ["ASTAROT/Speaking", "/ja/features/avatar-parameters"],
        ["SmartScreen", "/ja/guide/install"],
        ["VRChatが見つかりません", "/ja/guide/troubleshooting", "log"],
        ["vLLM-Omni", "/ja/features/talk-ai"],
        ["Silero VAD", "/ja/guide/models"],
        ["SHA-256", "/ja/guide/install"],
        ["config.json", "/ja/guide/privacy"],
        ["SteamVR", "/ja/features/vr"],
        ["glibc", "/ja/guide/requirements"],
        ["FUSE", "/ja/guide/install"],
        ["Whisper", "/ja/features/transcription"],
    ],
    en: [
        ["VB-CABLE", "/en/guide/windows-audio"],
        ["DeepL", "/en/features/translation"],
        ["Ctrl+Shift+Q", "/en/features/quick-chat"],
        ["mDNS", "/en/guide/troubleshooting"],
        ["PipeWire", "/en/guide/linux-audio"],
        ["OSCQuery", "/en/guide/troubleshooting"],
        ["voice changer", "/en/features/voice-conversion"],
        ["usage data", "/en/guide/privacy"],
        ["GGUF", "/en/features/tts"],
        ["2231", "/en/features/integrations"],
        ["2232", "/en/features/integrations"],
        ["VOICEVOX", "/en/features/tts"],
        ["virtual microphone", "/en/guide/windows-audio"],
        [".pth", "/en/guide/custom-models"],
        ["127.0.0.1:9000", "/en/guide/first-setup"],
        ["own model", "/en/guide/custom-models"],
        ["certificate", "/en/features/integrations"],
        ["OCR", "/en/features/chat-reading"],
        ["ASTAROT/Speaking", "/en/features/avatar-parameters"],
        ["SmartScreen", "/en/guide/install"],
        ["VRChat not found", "/en/guide/troubleshooting", "log"],
        ["vLLM-Omni", "/en/features/talk-ai"],
        ["Silero VAD", "/en/guide/models"],
        ["SHA-256", "/en/guide/install"],
        ["config.json", "/en/guide/privacy"],
        ["SteamVR", "/en/features/vr"],
        ["glibc", "/en/guide/requirements"],
        ["FUSE", "/en/guide/install"],
        ["Whisper", "/en/features/transcription"],
    ],
};

const failures = [];
const files = readdirSync(join(dist, "static"));
for (const [locale, words] of Object.entries(WORDS)) {
    const file = files.find((name) => name.startsWith(`search_index.${locale}.`) && name.endsWith(".json"));
    if (!file) {
        failures.push(`${locale}: no search index in ${join(dist, "static")}`);
        continue;
    }
    const pages = JSON.parse(readFileSync(join(dist, "static", file), "utf8"));
    const indexed = new Set(pages.map((page) => page.routePath));
    for (const name of readdirSync(join(dist, locale), { recursive: true })) {
        if (!name.endsWith(".html") || name === "index.html") continue;
        const route = `/${locale}/${name.replaceAll("\\", "/").replace(/\.html$/, "")}`;
        if (!indexed.has(route)) failures.push(`${file}: missing ${route}`);
    }
    const search = new LocalProvider();
    search.fetchSearchIndex = async () => pages;
    const routes = new Set();
    for (const { routePath } of pages) {
        if (routes.has(routePath)) failures.push(`${file}: duplicate search entry for ${routePath}`);
        routes.add(routePath);
    }
    await search.init({ currentLang: locale, currentVersion: "", versioned: false });
    for (const { routePath } of pages) {
        if (!routePath.startsWith(`/${locale}/`) || !existsSync(join(dist, `${routePath}.html`)))
            failures.push(`${file}: no ${locale} article at ${routePath}`);
    }
    for (const [word, page, kind] of words) {
        const [{ hits }] = await search.search({ keyword: word, limit: 50 });
        const found = hits.map((hit) => hit.routePath);
        if (!found.length) failures.push(`${locale}: nothing found for "${word}"`);
        else if (!found.includes(page))
            failures.push(`${locale}: "${word}" did not find ${page} (found ${found.slice(0, 5).join(", ")})`);
        else if (kind === "log" && !hits.some((hit) => hit.routePath === page && hit.content.includes(word)))
            failures.push(`${locale}: ${page} is missing the log message "${word}"`);
        else console.log(`${locale}: "${word}" → ${found.length} (${found.slice(0, 3).join(", ")})`);
    }
}
if (failures.length) {
    for (const failure of failures) console.error(failure);
    process.exit(1);
}
console.log("search ok");
