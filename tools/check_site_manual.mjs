// Checks the pages of the retired ASTAROT manual in the built guide
// (site/theme/lib/manualRedirects.mjs): each one is built, sends the reader on to the guide page
// that covered it, and that page is built in Japanese and in English.
//
//   node tools/check_site_manual.mjs site/dist
//
// The manual was published at /manual/ and /manual/<chapter> from 0.5.0 to 0.6.x; its addresses
// keep working (docs/design/site-redesign, 1.5).
// Exits 1 and names what is missing.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { runInNewContext } from "node:vm";

import { languageScript, MANUAL_REDIRECTS } from "../site/theme/lib/manualRedirects.mjs";

const root = resolve(import.meta.dirname, "..");
const dist = resolve(process.argv[2] ?? join(root, "site/dist"));
const SITE = "https://kein5.github.io/astarot/";
const BASE = "/astarot/";

const failures = [];
const htmlFor = (path) => (path.endsWith("/") ? `${path}index.html` : `${path}.html`).replace(/^\//, "");
const built = (path) => existsSync(join(dist, path));

// Keep the published URLs independent of the table that generates the redirects.
const destinations = new Map([
    ["/manual/", "/"],
    ["/manual/introduction", "/guide/introduction"],
    ["/manual/install", "/guide/install"],
    ["/manual/screens", "/guide/how-it-works"],
    ["/manual/translation", "/features/translation"],
    ["/manual/speech", "/features/transcription"],
    ["/manual/voice", "/features/tts"],
    ["/manual/chat-reading", "/features/chat-reading"],
    ["/manual/audio-and-vr", "/features/io-flow"],
    ["/manual/models", "/guide/models"],
    ["/manual/help", "/guide/troubleshooting"],
]);
if (MANUAL_REDIRECTS.length !== destinations.size)
    failures.push(`${MANUAL_REDIRECTS.length} manual pages, the manual had ${destinations.size}`);
for (const [path, to] of destinations) {
    const redirect = MANUAL_REDIRECTS.find((entry) => entry.path === path);
    if (!redirect) failures.push(`${path} has no redirect`);
    else if (redirect.to !== to) failures.push(`${path} redirects to ${redirect.to}, expected ${to}`);
    const file = htmlFor(path);
    if (!built(file)) {
        failures.push(`${file} is not built`);
        continue;
    }
    for (const locale of ["ja", "en"]) {
        const target = htmlFor(`/${locale}${to}`);
        if (!built(target)) failures.push(`${path} sends readers to ${target}, which is not built`);
    }
    const html = readFileSync(join(dist, file), "utf8");
    // In the head, before anything is drawn: the script that picks the language, the canonical
    // address and, without scripts, the Japanese page.
    const head = html.slice(0, html.indexOf("</head>"));
    const embedded = [...head.matchAll(/<script(?=[\s/>])[^>]*>(.*?)<\/script(?=[\s/>])[^>]*>/gis)].find(([, code]) =>
        code.includes("location.replace"),
    )?.[1];
    // Run only the generator from this checkout. The supplied HTML is data, even for a custom dist.
    const script = languageScript(BASE, "vrct-vox-docs-locale", to);
    if (embedded !== script) failures.push(`${path}: missing or changed redirect script in the head`);
    else {
        for (const [saved, browser, expected] of [
            ["en", "ja-JP", "en"],
            ["ja", "en-US", "ja"],
            [null, "ja-JP", "ja"],
            [null, "en-US", "en"],
        ]) {
            let destination;
            runInNewContext(
                script,
                {
                    localStorage: { getItem: (key) => (key === "vrct-vox-docs-locale" ? saved : null) },
                    navigator: { languages: [browser], language: browser },
                    document: { documentElement: { style: {} } },
                    location: {
                        replace: (url) => {
                            destination = url;
                        },
                    },
                },
                { filename: file, timeout: 1000 },
            );
            const target = `${BASE}${expected}${to}`;
            if (destination !== target)
                failures.push(`${path}: saved ${saved}, browser ${browser}: expected ${target}, got ${destination}`);
        }
    }
    const canonical = head.match(/<link\b[^>]*\srel=["']canonical["'][^>]*>/gi) ?? [];
    if (canonical.length !== 1) failures.push(`${path}: expected one canonical link, found ${canonical.length}`);
    else if (canonical[0].match(/\shref=["']([^"']*)["']/i)?.[1] !== `${SITE}ja${to}`)
        failures.push(`${path}: the canonical link does not name ${SITE}ja${to}`);
    const fallback = `${BASE}ja${to}`;
    if (!head.includes(`<noscript><meta http-equiv="refresh" content="0; url=${fallback}"></noscript>`))
        failures.push(`${path}: no refresh to ${fallback} for readers without scripts`);
    const refreshes = head.match(/<meta\b[^>]*\shttp-equiv\s*=\s*(?:"refresh"|'refresh'|refresh(?=[\s>]))/gi) ?? [];
    if (refreshes.length > 1)
        failures.push(`${path}: expected only the noscript refresh, found ${refreshes.length} refresh tags`);
    // The page itself links both languages for browsers that do not follow the redirect.
    const paragraphs = [...html.matchAll(/<p\b[^>]*?\slang="([^"]+)"[^>]*>(.*?)<\/p>/gs)];
    for (const locale of ["ja", "en"]) {
        const target = `${BASE}${locale}${to}`;
        const paragraph = paragraphs.find(([, lang]) => lang === locale)?.[2] ?? "";
        const link = paragraph.match(/<a\b[^>]*?\shref="([^"]+)"[^>]*>(.*?)<\/a>/s);
        const href = link?.[1];
        if (href !== target)
            failures.push(`${path}: the ${locale} link should open ${target}, got ${href ?? "no link"}`);
        else if (!link[2].trim()) failures.push(`${path}: the ${locale} link has no text`);
    }
}

// Redirects have no guide content. Rspress puts language-neutral pages in a separate index.
for (const file of readdirSync(join(dist, "static"))) {
    if (!file.startsWith("search_index.") || !file.endsWith(".json")) continue;
    const pages = JSON.parse(readFileSync(join(dist, "static", file), "utf8"));
    for (const { routePath } of pages) {
        if (routePath.startsWith("/manual/")) failures.push(`${file}: indexed manual redirect ${routePath}`);
    }
}

// The manual's icon stays where tools/astarot_favicon_small.py writes it.
const icon = "manual/brand/favicon.ico";
if (!built(icon)) failures.push(`${icon} is missing`);
else if (!readFileSync(join(dist, icon)).equals(readFileSync(join(root, "site/public", icon))))
    failures.push(`${icon} differs from site/public/${icon}`);

if (failures.length) {
    console.error(failures.join("\n"));
    process.exit(1);
}
console.log(`manual ok (${MANUAL_REDIRECTS.length} pages send readers to the guide in 2 languages)`);
