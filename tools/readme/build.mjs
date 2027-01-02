#!/usr/bin/env node
// Generates ASTAROT's responsive light/dark SVG figures in assets/readme/ and writes
// draw-readme.config.json from one shared data source.
//
// Usage:
//   node tools/readme/build.mjs
//   node <draw-readme-skill>/scripts/picture.mjs rebuild README.md

import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "..", "..");
const OUT_DIR = resolve(ROOT, "assets", "readme");
const CONFIG_PATH = resolve(ROOT, "draw-readme.config.json");
const BRAND_LOGO_PATH = resolve(ROOT, "docs", "brand", "astarot", "logo-horizontal-dark.svg");

const FONT_SANS =
    '-apple-system,BlinkMacSystemFont,"Segoe UI","Noto Sans",Helvetica,Arial,sans-serif,"Apple Color Emoji","Segoe UI Emoji"';
const FONT_MONO = 'ui-monospace,SFMono-Regular,"SF Mono",Menlo,Consolas,"Liberation Mono",monospace';

const TIERS = [
    { id: "narrow", suffix: "-narrow", width: 324, minText: 14 },
    { id: "compact", suffix: "-compact", width: 460, minText: 15 },
    { id: "mid", suffix: "-mid", width: 620, minText: 14 },
    { id: "wide", suffix: "", width: 838, minText: 13 },
];

// Palettes derived from site/theme/tokens.css (Graphite light & dark) and DESIGN.md
// (Dark Plum #261633, Lilac #a47af5, Off-White #fafafc, teal audio / purple text / green running).
const PALETTES = {
    light: {
        pageBgs: ["#ffffff"],
        panel: "#f6f6f8",
        panelBorder: "#d4d4d8",
        card: "#ffffff",
        cardOut: "#f1f2f7",
        cardBorder: "#c8c9d0",
        cardBorderStrong: "#72737c",
        cardFocalFill: "#eef0fa",
        cardFocalBorder: "#5b67ad",
        pluginFill: "#f8f7fc",
        pluginBorder: "#6a59b5",
        fg: "#1e1e20",
        brandMark: "#261633",
        secondary: "#45464d",
        muted: "#575860",
        accent: "#485291",
        audio: "#0f766e",
        textPort: "#5b46b2",
        speech: "#485291",
        running: "#15803d",
        barTrack: "#e4e5ec",
        barHighlight: "#485291",
        barOther: "#686a76",
        gridDot: "rgba(30,30,32,0.11)",
        rule: "#dcdde3",
        pillBg: "#eceef8",
        pulse: "#485291",
    },
    dark: {
        pageBgs: ["#0d1117", "#212830", "#010409"],
        panel: "#19191d",
        panelBorder: "#3f4048",
        card: "#25252b",
        cardOut: "#2c2c34",
        cardBorder: "#484954",
        cardBorderStrong: "#828492",
        cardFocalFill: "#2a2c40",
        cardFocalBorder: "#8491d6",
        pluginFill: "#232130",
        pluginBorder: "#a47af5",
        fg: "#fafafc",
        brandMark: "#fafafc",
        secondary: "#cbcdd6",
        muted: "#a6a8b4",
        accent: "#9ca8e1",
        audio: "#4fd1c5",
        textPort: "#b592ff",
        speech: "#b6bfe8",
        running: "#5fcf8c",
        barTrack: "#353640",
        barHighlight: "#9aa8f0",
        barOther: "#8a8d9e",
        gridDot: "rgba(255,255,255,0.09)",
        rule: "#363740",
        pillBg: "#2e3148",
        pulse: "#cad1ef",
    },
};

// --- WCAG 2.x contrast verification (verification.md section 4) ---

function parseHex(hex) {
    const clean = hex.replace("#", "");
    const n = Number.parseInt(clean, 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function relLuminance(hex) {
    const [r, g, b] = parseHex(hex).map((v) => {
        const s = v / 255;
        return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrastRatio(fgHex, bgHex) {
    const l1 = relLuminance(fgHex);
    const l2 = relLuminance(bgHex);
    const hi = Math.max(l1, l2);
    const lo = Math.min(l1, l2);
    return (hi + 0.05) / (lo + 0.05);
}

function verifyPalettes() {
    const failures = [];
    for (const [theme, p] of Object.entries(PALETTES)) {
        const checks = [
            // Body & secondary text on panel, card, focal card, output card, plugin card
            ["fg on panel", p.fg, p.panel, 4.5],
            ["fg on card", p.fg, p.card, 4.5],
            ["fg on cardOut", p.fg, p.cardOut, 4.5],
            ["fg on cardFocalFill", p.fg, p.cardFocalFill, 4.5],
            ["fg on pluginFill", p.fg, p.pluginFill, 4.5],
            ["brandMark on panel", p.brandMark, p.panel, 4.5],
            ["secondary on panel", p.secondary, p.panel, 4.5],
            ["secondary on card", p.secondary, p.card, 4.5],
            ["muted on panel", p.muted, p.panel, 4.5],
            ["muted on card", p.muted, p.card, 4.5],
            ["muted on cardOut", p.muted, p.cardOut, 4.5],
            ["accent on panel", p.accent, p.panel, 4.5],
            ["accent on card", p.accent, p.card, 4.5],
            ["accent on cardFocalFill", p.accent, p.cardFocalFill, 4.5],
            ["accent on pillBg", p.accent, p.pillBg, 4.5],
            // Semantic wires, ports, bars (>= 3.0:1 graphical contrast on panel and card)
            ["audio wire on panel", p.audio, p.panel, 3.0],
            ["textPort wire on panel", p.textPort, p.panel, 3.0],
            ["speech wire on panel", p.speech, p.panel, 3.0],
            ["running dot on card", p.running, p.card, 3.0],
            ["barHighlight on panel", p.barHighlight, p.panel, 3.0],
            ["barOther on panel", p.barOther, p.panel, 3.0],
            ["cardBorderStrong on panel", p.cardBorderStrong, p.panel, 3.0],
        ];
        for (const [label, fg, bg, minRatio] of checks) {
            const ratio = contrastRatio(fg, bg);
            if (ratio < minRatio) {
                failures.push(`${theme}: ${label} (${fg} on ${bg}) = ${ratio.toFixed(2)}:1 < ${minRatio}:1`);
            }
        }
        // Also check text colors against every GitHub page background in case any element sits near edges
        for (const pageBg of p.pageBgs) {
            for (const [label, fg, minRatio] of [
                ["fg on page", p.fg, 4.5],
                ["muted on page", p.muted, 4.5],
                ["accent on page", p.accent, 4.5],
            ]) {
                const ratio = contrastRatio(fg, pageBg);
                if (ratio < minRatio) {
                    failures.push(`${theme}: ${label} (${fg} on ${pageBg}) = ${ratio.toFixed(2)}:1 < ${minRatio}:1`);
                }
            }
        }
    }
    if (failures.length > 0) {
        throw new Error(`Palette contrast check failed:\n  ${failures.join("\n  ")}`);
    }
}

// --- Load official brand vectors directly from docs/brand/astarot/logo-horizontal-dark.svg ---

function loadBrandPaths() {
    const raw = readFileSync(BRAND_LOGO_PATH, "utf8");
    const matches = [...raw.matchAll(/<path d="([^"]+)"/g)].map((m) => m[1]);
    if (matches.length < 2) {
        throw new Error(`Expected symbol and wordmark paths in ${BRAND_LOGO_PATH}`);
    }
    return { symbolPath: matches[0], wordmarkPath: matches[1] };
}

// --- Shared SVG helpers ---

const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const r = (n) => Math.round(n * 2) / 2;

function arrowHead(x, y, dir, cls) {
    // Small crisp arrowhead ending right at (x, y)
    if (dir === "right") {
        return `<path d="M${r(x - 6)} ${r(y - 3.5)} L${r(x)} ${r(y)} L${r(x - 6)} ${r(y + 3.5)} Z" class="${cls}"/>`;
    }
    if (dir === "down") {
        return `<path d="M${r(x - 3.5)} ${r(y - 6)} L${r(x)} ${r(y)} L${r(x + 3.5)} ${r(y - 6)} Z" class="${cls}"/>`;
    }
    return `<path d="M${r(x + 6)} ${r(y - 3.5)} L${r(x)} ${r(y)} L${r(x + 6)} ${r(y + 3.5)} Z" class="${cls}"/>`;
}

function baseStyle(p, extraCss = "") {
    return `<style>
svg{font-family:${FONT_SANS}}
.panel{fill:${p.panel};stroke:${p.panelBorder};stroke-width:1}
.card{fill:${p.card};stroke:${p.cardBorder};stroke-width:1}
.card-out{fill:${p.cardOut};stroke:${p.cardBorderStrong};stroke-width:1}
.card-focal{fill:${p.cardFocalFill};stroke:${p.cardFocalBorder};stroke-width:1.4}
.card-plugin{fill:${p.pluginFill};stroke:${p.pluginBorder};stroke-width:1.2;stroke-dasharray:5 3.5}
.pill{fill:${p.pillBg};stroke:${p.cardFocalBorder};stroke-width:1}
.rule{stroke:${p.rule};stroke-width:1}
.rule-dash{stroke:${p.panelBorder};stroke-width:1;stroke-dasharray:4 4}
.brand{fill:${p.brandMark}}
.fg{fill:${p.fg}}
.sec{fill:${p.secondary}}
.muted{fill:${p.muted}}
.accent{fill:${p.accent}}
.mono{font-family:${FONT_MONO}}
.w-audio{fill:none;stroke:${p.audio};stroke-width:2;stroke-linecap:round;stroke-linejoin:round}
.w-text{fill:none;stroke:${p.textPort};stroke-width:2;stroke-linecap:round;stroke-linejoin:round}
.w-speech{fill:none;stroke:${p.speech};stroke-width:2;stroke-dasharray:5 3.5;stroke-linecap:round;stroke-linejoin:round}
.p-audio{fill:${p.audio}}
.p-text{fill:${p.textPort}}
.p-speech{fill:${p.speech}}
.p-run{fill:${p.running}}
.bar-track{fill:${p.barTrack}}
.bar-hi{fill:${p.barHighlight}}
.bar-other{fill:${p.barOther}}
.pulse{fill:none;stroke:${p.pulse};stroke-width:2.6;stroke-linecap:round;stroke-dasharray:14 100;animation:flowPulse 4.6s linear infinite}
.pulse-d1{animation-delay:-1.5s}
.pulse-d2{animation-delay:-3.0s}
@keyframes flowPulse{0%{stroke-dashoffset:114;opacity:0}12%{opacity:0.95}82%{opacity:0.95}100%{stroke-dashoffset:-14;opacity:0}}
@media (prefers-reduced-motion: reduce){*{animation:none!important}.pulse{opacity:0!important}}
${extraCss}
</style>`;
}

function wrapSvg(w, h, p, body, { gridId = "g", extraCss = "" } = {}) {
    const defs = `<defs><pattern id="${gridId}" width="20" height="20" patternUnits="userSpaceOnUse"><circle cx="10" cy="10" r="1" fill="${p.gridDot}"/></pattern></defs>`;
    const frame = `<rect x="0.5" y="0.5" width="${w - 1}" height="${h - 1}" rx="12" class="panel"/><rect x="1" y="1" width="${w - 2}" height="${h - 2}" rx="11.5" fill="url(#${gridId})"/>`;
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">${baseStyle(p, extraCss)}${defs}${frame}${body}</svg>\n`;
}

// ============================================================================
// Shared data (single source of truth for figures + alt text)
// ============================================================================

const BRAND_SUBTITLE = "Speech, Translation, Accessibility, Revoicing & OCR Toolkit";

const IDLE_MEMORY_DATA = {
    title: "Idle memory on Windows",
    subtitle: "Median working set (MiB) · Dec 26, 2026",
    maxValue: 678.77,
    rows: [
        { app: "ASTAROT 0.10.0", value: 113.17, highlight: true },
        { app: "VRCLT 2.2.2", value: 141.89, highlight: false },
        { app: "TTS Voice Wizard 1.8.0.2", value: 167.28, highlight: false },
        { app: "Kikitan Translator 2.0.2", value: 578.65, highlight: false },
        { app: "VRCTextboxSTT 2.1.5", value: 652.29, highlight: false },
        { app: "VRCT 4.0.0", value: 678.77, highlight: false },
    ],
};

// ============================================================================
// Figure 1: hero — Official ASTAROT lockup + restrained node signal chain
// ============================================================================

function drawHero(w, theme, brand) {
    const p = PALETTES[theme];
    const parts = [];

    if (w === 838) {
        const h = 224;
        // Brand lockup centered horizontally across the studio header
        const symScale = 0.285;
        const wmScale = 0.375;
        const lockupX = 136;
        parts.push(
            `<g transform="translate(${lockupX},24) scale(${symScale})"><path d="${brand.symbolPath}" class="brand" fill-rule="evenodd" transform="translate(12.5,9.5)"/></g>`,
        );
        parts.push(
            `<g transform="translate(${lockupX + 108},32) scale(${wmScale})"><path d="${brand.wordmarkPath}" class="brand" fill-rule="evenodd"/></g>`,
        );
        parts.push(
            `<text x="${lockupX + 108}" y="106" font-size="16" font-weight="600" class="sec">${esc(BRAND_SUBTITLE)}</text>`,
        );
        parts.push(`<line x1="28" y1="130" x2="${w - 28}" y2="130" class="rule"/>`);

        // Restrained 4-node horizontal signal chain
        const nodes = [
            { x: 28, w: 174, label: "Audio &amp; text", portR: "p-audio", cls: "card" },
            { x: 230, w: 196, label: "ASR · Translate · OCR", portL: "p-audio", portR: "p-text", cls: "card-focal" },
            { x: 454, w: 204, label: "Captions · TTS · RVC", portL: "p-text", portR: "p-speech", cls: "card-out" },
            { x: 686, w: 124, label: "+ Plugins", portL: "p-speech", cls: "card-plugin" },
        ];
        const ny = 150;
        const nh = 50;
        const cy = ny + nh / 2;

        // Wires & pulses (arrowheads stop cleanly at port circle rim x - 4)
        parts.push(`<path d="M206 ${cy} L221 ${cy}" class="w-audio"/>${arrowHead(226, cy, "right", "p-audio")}`);
        parts.push(`<path d="M430 ${cy} L445 ${cy}" class="w-text"/>${arrowHead(450, cy, "right", "p-text")}`);
        parts.push(`<path d="M662 ${cy} L677 ${cy}" class="w-speech"/>${arrowHead(682, cy, "right", "p-speech")}`);
        parts.push(`<path d="M206 ${cy} L221 ${cy}" class="pulse" pathLength="100"/>`);
        parts.push(`<path d="M430 ${cy} L445 ${cy}" class="pulse pulse-d1" pathLength="100"/>`);
        parts.push(`<path d="M662 ${cy} L677 ${cy}" class="pulse pulse-d2" pathLength="100"/>`);

        for (const n of nodes) {
            parts.push(`<rect x="${n.x}" y="${ny}" width="${n.w}" height="${nh}" rx="8" class="${n.cls}"/>`);
            if (n.portL) parts.push(`<circle cx="${n.x}" cy="${cy}" r="3.5" class="${n.portL}"/>`);
            if (n.portR) parts.push(`<circle cx="${n.x + n.w}" cy="${cy}" r="3.5" class="${n.portR}"/>`);
            const textCls = n.cls === "card-plugin" ? "accent" : "fg";
            parts.push(
                `<text x="${r(n.x + n.w / 2)}" y="${cy + 5}" text-anchor="middle" font-size="14" font-weight="600" class="${textCls}">${n.label}</text>`,
            );
        }
        return wrapSvg(w, h, p, parts.join(""), { gridId: `hero-${w}-${theme}` });
    }

    if (w === 620) {
        const h = 236;
        const symScale = 0.255;
        const wmScale = 0.34;
        const lockupX = 36;
        parts.push(
            `<g transform="translate(${lockupX},24) scale(${symScale})"><path d="${brand.symbolPath}" class="brand" fill-rule="evenodd" transform="translate(12.5,9.5)"/></g>`,
        );
        parts.push(
            `<g transform="translate(${lockupX + 96},31) scale(${wmScale})"><path d="${brand.wordmarkPath}" class="brand" fill-rule="evenodd"/></g>`,
        );
        parts.push(
            `<text x="${lockupX + 96}" y="100" font-size="15" font-weight="600" class="sec">${esc(BRAND_SUBTITLE)}</text>`,
        );
        parts.push(`<line x1="24" y1="122" x2="${w - 24}" y2="122" class="rule"/>`);

        // 2x2 balanced grid on mid width (14.5px labels, generous breathing room)
        const cw = 270;
        const ch = 40;
        const x1 = 24;
        const x2 = 326;
        const y1 = 138;
        const y2 = 186;

        // Connectors
        parts.push(
            `<path d="M${x1 + cw} ${y1 + ch / 2} L${x2 - 7} ${y1 + ch / 2}" class="w-audio"/>${arrowHead(x2 - 3, y1 + ch / 2, "right", "p-audio")}`,
        );
        parts.push(
            `<path d="M${x1 + cw} ${y2 + ch / 2} L${x2 - 7} ${y2 + ch / 2}" class="w-speech"/>${arrowHead(x2 - 3, y2 + ch / 2, "right", "p-speech")}`,
        );
        parts.push(`<path d="M${x1 + cw} ${y1 + ch / 2} L${x2 - 7} ${y1 + ch / 2}" class="pulse" pathLength="100"/>`);

        const cards = [
            { x: x1, y: y1, label: "Audio &amp; text inputs", cls: "card", dot: "p-audio" },
            { x: x2, y: y1, label: "ASR · Translation · OCR", cls: "card-focal", dot: "p-text" },
            { x: x1, y: y2, label: "Captions · TTS · RVC", cls: "card-out", dot: "p-speech" },
            { x: x2, y: y2, label: "+ Extensible plugins", cls: "card-plugin", dot: "p-run" },
        ];
        for (const c of cards) {
            parts.push(`<rect x="${c.x}" y="${c.y}" width="${cw}" height="${ch}" rx="8" class="${c.cls}"/>`);
            parts.push(`<circle cx="${c.x + 16}" cy="${c.y + ch / 2}" r="4" class="${c.dot}"/>`);
            const textCls = c.cls === "card-plugin" ? "accent" : "fg";
            parts.push(
                `<text x="${c.x + 28}" y="${c.y + 25.5}" font-size="15" font-weight="600" class="${textCls}">${c.label}</text>`,
            );
        }
        return wrapSvg(w, h, p, parts.join(""), { gridId: `hero-${w}-${theme}` });
    }

    if (w === 460) {
        const h = 258;
        const symScale = 0.23;
        const wmScale = 0.305;
        parts.push(
            `<g transform="translate(24,22) scale(${symScale})"><path d="${brand.symbolPath}" class="brand" fill-rule="evenodd" transform="translate(12.5,9.5)"/></g>`,
        );
        parts.push(
            `<g transform="translate(110,30) scale(${wmScale})"><path d="${brand.wordmarkPath}" class="brand" fill-rule="evenodd"/></g>`,
        );
        parts.push(
            `<text x="24" y="108" font-size="15.5" font-weight="600" class="sec">Speech, Translation, Accessibility,</text>`,
        );
        parts.push(
            `<text x="24" y="128" font-size="15.5" font-weight="600" class="sec">Revoicing &amp; OCR Toolkit</text>`,
        );
        parts.push(`<line x1="20" y1="144" x2="${w - 20}" y2="144" class="rule"/>`);

        const cw = 200;
        const ch = 42;
        const x1 = 20;
        const x2 = 240;
        const y1 = 158;
        const y2 = 206;
        parts.push(
            `<path d="M${x1 + cw} ${y1 + ch / 2} L${x2 - 6} ${y1 + ch / 2}" class="w-audio"/>${arrowHead(x2 - 2, y1 + ch / 2, "right", "p-audio")}`,
        );
        parts.push(
            `<path d="M${x1 + cw} ${y2 + ch / 2} L${x2 - 6} ${y2 + ch / 2}" class="w-speech"/>${arrowHead(x2 - 2, y2 + ch / 2, "right", "p-speech")}`,
        );

        const cards = [
            { x: x1, y: y1, label: "Audio &amp; text", cls: "card", dot: "p-audio" },
            { x: x2, y: y1, label: "ASR · Translate", cls: "card-focal", dot: "p-text" },
            { x: x1, y: y2, label: "Captions · TTS", cls: "card-out", dot: "p-speech" },
            { x: x2, y: y2, label: "RVC · Plugins", cls: "card-plugin", dot: "p-run" },
        ];
        for (const c of cards) {
            parts.push(`<rect x="${c.x}" y="${c.y}" width="${cw}" height="${ch}" rx="8" class="${c.cls}"/>`);
            parts.push(`<circle cx="${c.x + 14}" cy="${c.y + ch / 2}" r="4" class="${c.dot}"/>`);
            const textCls = c.cls === "card-plugin" ? "accent" : "fg";
            parts.push(
                `<text x="${c.x + 26}" y="${c.y + 26.5}" font-size="15.5" font-weight="600" class="${textCls}">${c.label}</text>`,
            );
        }
        return wrapSvg(w, h, p, parts.join(""), { gridId: `hero-${w}-${theme}` });
    }

    // narrow (324px) — every font >= 14px, 2x2 full-width cards
    const h = 268;
    const symScale = 0.185;
    const wmScale = 0.245;
    parts.push(
        `<g transform="translate(16,18) scale(${symScale})"><path d="${brand.symbolPath}" class="brand" fill-rule="evenodd" transform="translate(12.5,9.5)"/></g>`,
    );
    parts.push(
        `<g transform="translate(82,26) scale(${wmScale})"><path d="${brand.wordmarkPath}" class="brand" fill-rule="evenodd"/></g>`,
    );
    parts.push(
        `<text x="16" y="96" font-size="14.5" font-weight="600" class="sec">Speech, Translation, Accessibility,</text>`,
    );
    parts.push(
        `<text x="16" y="116" font-size="14.5" font-weight="600" class="sec">Revoicing &amp; OCR Toolkit</text>`,
    );
    parts.push(`<line x1="16" y1="132" x2="${w - 16}" y2="132" class="rule"/>`);

    const cw = 138;
    const ch = 48;
    const x1 = 16;
    const x2 = 170;
    const y1 = 146;
    const y2 = 204;
    parts.push(
        `<path d="M${x1 + cw} ${y1 + ch / 2} L${x2 - 5} ${y1 + ch / 2}" class="w-audio"/>${arrowHead(x2 - 1, y1 + ch / 2, "right", "p-audio")}`,
    );
    parts.push(
        `<path d="M${x1 + cw} ${y2 + ch / 2} L${x2 - 5} ${y2 + ch / 2}" class="w-speech"/>${arrowHead(x2 - 1, y2 + ch / 2, "right", "p-speech")}`,
    );

    const cards = [
        { x: x1, y: y1, label: "Audio · Text", cls: "card", dot: "p-audio" },
        { x: x2, y: y1, label: "ASR · OCR", cls: "card-focal", dot: "p-text" },
        { x: x1, y: y2, label: "TTS · RVC", cls: "card-out", dot: "p-speech" },
        { x: x2, y: y2, label: "+ Plugins", cls: "card-plugin", dot: "p-run" },
    ];
    for (const c of cards) {
        parts.push(`<rect x="${c.x}" y="${c.y}" width="${cw}" height="${ch}" rx="8" class="${c.cls}"/>`);
        parts.push(`<circle cx="${c.x + 13}" cy="${c.y + ch / 2}" r="3.5" class="${c.dot}"/>`);
        const textCls = c.cls === "card-plugin" ? "accent" : "fg";
        parts.push(
            `<text x="${c.x + 24}" y="${c.y + 29}" font-size="14.5" font-weight="600" class="${textCls}">${c.label}</text>`,
        );
    }
    return wrapSvg(w, h, p, parts.join(""), { gridId: `hero-${w}-${theme}` });
}

// ============================================================================
// Figure 2: workflow — Default workflow node graph (Outgoing + Incoming + Plugins)
// ============================================================================

function drawWorkflow(w, theme) {
    const p = PALETTES[theme];
    const parts = [];

    if (w === 838) {
        const h = 474;
        // Header & port legend
        parts.push(`<text x="24" y="34" font-size="16" font-weight="700" class="fg">Default workflow overview</text>`);
        parts.push(
            `<circle cx="516" cy="29" r="4" class="p-audio"/><text x="526" y="34" font-size="13.5" font-weight="500" class="sec">Audio</text>`,
        );
        parts.push(
            `<circle cx="584" cy="29" r="4" class="p-text"/><text x="594" y="34" font-size="13.5" font-weight="500" class="sec">Text</text>`,
        );
        parts.push(
            `<line x1="642" y1="29" x2="664" y2="29" class="w-speech"/><text x="672" y="34" font-size="13.5" font-weight="500" class="sec">Speech</text>`,
        );
        parts.push(
            `<rect x="738" y="22" width="16" height="14" rx="3" class="card-plugin"/><text x="760" y="34" font-size="13.5" font-weight="500" class="sec">Plugin</text>`,
        );
        parts.push(`<line x1="24" y1="48" x2="${w - 24}" y2="48" class="rule"/>`);

        // Lane 1 header
        parts.push(
            `<text x="24" y="72" font-size="14" font-weight="600" class="accent">From you to others — chat, speech and voice conversion</text>`,
        );

        // Outgoing wires (arrowheads terminate cleanly at port circle rim x - 4)
        parts.push(`<path d="M168 114 L193 114" class="w-audio"/>${arrowHead(198, 114, "right", "p-audio")}`);
        parts.push(
            `<path d="M346 114 C362 114, 362 139, 377 139" class="w-text"/>${arrowHead(382, 139, "right", "p-text")}`,
        );
        parts.push(
            `<path d="M346 178 C362 178, 362 155, 377 155" class="w-text"/>${arrowHead(382, 155, "right", "p-text")}`,
        );
        parts.push(
            `<path d="M514 139 C562 139, 608 113, 663 113" class="w-text"/>${arrowHead(668, 113, "right", "p-text")}`,
        );
        parts.push(
            `<path d="M514 155 C526 155, 526 174, 537 174" class="w-text"/>${arrowHead(542, 174, "right", "p-text")}`,
        );
        parts.push(
            `<path d="M646 174 C656 174, 656 195, 663 195" class="w-speech"/>${arrowHead(668, 195, "right", "p-speech")}`,
        );
        parts.push(`<path d="M94 140 L94 234 L537 234" class="w-audio"/>${arrowHead(542, 234, "right", "p-audio")}`);
        parts.push(
            `<path d="M646 234 C656 234, 656 213, 663 213" class="w-audio"/>${arrowHead(668, 213, "right", "p-audio")}`,
        );

        // Pulses on outgoing paths
        parts.push(`<path d="M168 114 L193 114" class="pulse" pathLength="100"/>`);
        parts.push(`<path d="M514 139 C562 139, 608 113, 663 113" class="pulse pulse-d1" pathLength="100"/>`);

        // Outgoing nodes (explicit port arrays so every wire connects flush to a port circle)
        const outNodes = [
            {
                x: 24,
                y: 88,
                w: 140,
                h: 52,
                title: "Microphone",
                sub: "Audio input",
                cls: "card",
                pR: [[114, "p-audio"]],
            },
            {
                x: 202,
                y: 88,
                w: 140,
                h: 52,
                title: "ASR",
                sub: "speech.cpp",
                cls: "card",
                pL: [[114, "p-audio"]],
                pR: [[114, "p-text"]],
            },
            {
                x: 202,
                y: 152,
                w: 140,
                h: 52,
                title: "Text input",
                sub: "Quick Chat",
                cls: "card",
                pR: [[178, "p-text"]],
            },
            {
                x: 386,
                y: 120,
                w: 124,
                h: 54,
                title: "Translation",
                sub: "Local / API",
                cls: "card-focal",
                pL: [
                    [139, "p-text"],
                    [155, "p-text"],
                ],
                pR: [
                    [139, "p-text"],
                    [155, "p-text"],
                ],
            },
            {
                x: 546,
                y: 148,
                w: 96,
                h: 52,
                title: "TTS",
                sub: "speech.cpp",
                cls: "card",
                pL: [[174, "p-text"]],
                pR: [[174, "p-speech"]],
            },
            {
                x: 546,
                y: 208,
                w: 96,
                h: 52,
                title: "RVC",
                sub: "Voice",
                cls: "card",
                pL: [[234, "p-audio"]],
                pR: [[234, "p-audio"]],
            },
            {
                x: 672,
                y: 86,
                w: 142,
                h: 54,
                title: "VRChat chat",
                sub: "OSC · Log",
                cls: "card-out",
                pL: [[113, "p-text"]],
            },
            {
                x: 672,
                y: 176,
                w: 142,
                h: 54,
                title: "Virtual mic",
                sub: "VRChat · Calls",
                cls: "card-out",
                pL: [
                    [195, "p-speech"],
                    [213, "p-audio"],
                ],
            },
        ];
        for (const n of outNodes) {
            parts.push(`<rect x="${n.x}" y="${n.y}" width="${n.w}" height="${n.h}" rx="8" class="${n.cls}"/>`);
            for (const [py, cls] of n.pL ?? []) parts.push(`<circle cx="${n.x}" cy="${py}" r="3.5" class="${cls}"/>`);
            for (const [py, cls] of n.pR ?? [])
                parts.push(`<circle cx="${n.x + n.w}" cy="${py}" r="3.5" class="${cls}"/>`);
            parts.push(
                `<text x="${n.x + 12}" y="${n.y + 23}" font-size="14" font-weight="600" class="fg">${esc(n.title)}</text>`,
            );
            parts.push(`<text x="${n.x + 12}" y="${n.y + 42}" font-size="13" class="muted">${esc(n.sub)}</text>`);
        }

        // Divider between lanes
        parts.push(`<line x1="24" y1="274" x2="${w - 24}" y2="274" class="rule-dash"/>`);

        // Lane 2 header
        parts.push(
            `<text x="24" y="298" font-size="14" font-weight="600" class="accent">From others to you — captions, translation and chat reading</text>`,
        );

        // Incoming wires
        parts.push(`<path d="M168 338 L193 338" class="w-audio"/>${arrowHead(198, 338, "right", "p-audio")}`);
        parts.push(
            `<path d="M346 338 C362 338, 362 356, 377 356" class="w-text"/>${arrowHead(382, 356, "right", "p-text")}`,
        );
        parts.push(
            `<path d="M346 396 C362 396, 362 372, 377 372" class="w-text"/>${arrowHead(382, 372, "right", "p-text")}`,
        );
        parts.push(`<path d="M514 364 L663 364" class="w-text"/>${arrowHead(668, 364, "right", "p-text")}`);
        parts.push(`<path d="M514 364 L663 364" class="pulse pulse-d2" pathLength="100"/>`);

        const inNodes = [
            {
                x: 24,
                y: 312,
                w: 140,
                h: 52,
                title: "Speaker audio",
                sub: "Other voices",
                cls: "card",
                pR: [[338, "p-audio"]],
            },
            {
                x: 202,
                y: 312,
                w: 140,
                h: 52,
                title: "ASR",
                sub: "speech.cpp",
                cls: "card",
                pL: [[338, "p-audio"]],
                pR: [[338, "p-text"]],
            },
            { x: 202, y: 372, w: 140, h: 48, title: "Chat reading", sub: "OCR", cls: "card", pR: [[396, "p-text"]] },
            {
                x: 386,
                y: 336,
                w: 124,
                h: 56,
                title: "Translation",
                sub: "Local / API",
                cls: "card-focal",
                pL: [
                    [356, "p-text"],
                    [372, "p-text"],
                ],
                pR: [[364, "p-text"]],
            },
            {
                x: 672,
                y: 336,
                w: 142,
                h: 56,
                title: "Captions",
                sub: "VR · Desktop",
                cls: "card-out",
                pL: [[364, "p-text"]],
            },
        ];
        for (const n of inNodes) {
            parts.push(`<rect x="${n.x}" y="${n.y}" width="${n.w}" height="${n.h}" rx="8" class="${n.cls}"/>`);
            for (const [py, cls] of n.pL ?? []) parts.push(`<circle cx="${n.x}" cy="${py}" r="3.5" class="${cls}"/>`);
            for (const [py, cls] of n.pR ?? [])
                parts.push(`<circle cx="${n.x + n.w}" cy="${py}" r="3.5" class="${cls}"/>`);
            parts.push(
                `<text x="${n.x + 12}" y="${n.y + 23}" font-size="14" font-weight="600" class="fg">${esc(n.title)}</text>`,
            );
            parts.push(`<text x="${n.x + 12}" y="${n.y + 41}" font-size="13" class="muted">${esc(n.sub)}</text>`);
        }

        // Plugin bar at bottom
        parts.push(`<rect x="24" y="432" width="${w - 48}" height="28" rx="6" class="card-plugin"/>`);
        parts.push(
            `<text x="${w / 2}" y="451" text-anchor="middle" font-size="13.5" font-weight="600" class="accent">+ Plugins extend the graph: text processing, inputs, events, actions and audio workers</text>`,
        );
        return wrapSvg(w, h, p, parts.join(""), { gridId: `wf-${w}-${theme}` });
    }

    if (w === 620) {
        const h = 544;
        parts.push(`<text x="20" y="34" font-size="16" font-weight="700" class="fg">Default workflow overview</text>`);
        parts.push(
            `<circle cx="384" cy="29" r="4" class="p-audio"/><text x="394" y="34" font-size="14" font-weight="500" class="sec">Audio</text>`,
        );
        parts.push(
            `<circle cx="456" cy="29" r="4" class="p-text"/><text x="466" y="34" font-size="14" font-weight="500" class="sec">Text</text>`,
        );
        parts.push(
            `<line x1="518" y1="29" x2="538" y2="29" class="w-speech"/><text x="546" y="34" font-size="14" font-weight="500" class="sec">Speech</text>`,
        );
        parts.push(`<line x1="20" y1="48" x2="${w - 20}" y2="48" class="rule"/>`);

        // Lane 1: 3 clean columns (Inputs -> Processing -> Outputs)
        parts.push(`<text x="28" y="72" font-size="14.5" font-weight="600" class="accent">From you to others</text>`);
        const c1 = 28;
        const c2 = 228;
        const c3 = 428;
        const cw = 166;

        // Wires lane 1 (routed cleanly outside cards; arrowheads stop at port rim)
        parts.push(
            `<path d="M${c1 + cw + 4} 112 L${c2 - 9} 112" class="w-text"/>${arrowHead(c2 - 4, 112, "right", "p-text")}`,
        );
        parts.push(
            `<path d="M${c1 + cw + 4} 182 C${c2 - 14} 182, ${c2 - 14} 130, ${c2 - 9} 130" class="w-text"/>${arrowHead(c2 - 4, 130, "right", "p-text")}`,
        );
        parts.push(
            `<path d="M${c2 + cw + 4} 112 L${c3 - 9} 112" class="w-text"/>${arrowHead(c3 - 4, 112, "right", "p-text")}`,
        );
        parts.push(
            `<path d="M${c2 + cw / 2} 144 L${c2 + cw / 2} 152" class="w-text"/>${arrowHead(c2 + cw / 2, 156, "down", "p-text")}`,
        );
        parts.push(
            `<path d="M${c2 + cw + 4} 184 L${c3 - 9} 184" class="w-speech"/>${arrowHead(c3 - 4, 184, "right", "p-speech")}`,
        );
        parts.push(
            `<path d="M${c1 - 4} 112 L13 112 L13 248 L${c2 - 9} 248" class="w-audio"/>${arrowHead(c2 - 4, 248, "right", "p-audio")}`,
        );
        parts.push(
            `<path d="M${c2 + cw + 4} 248 C${c3 - 14} 248, ${c3 - 14} 206, ${c3 - 9} 206" class="w-audio"/>${arrowHead(c3 - 4, 206, "right", "p-audio")}`,
        );
        parts.push(`<path d="M${c2 + cw + 4} 112 L${c3 - 9} 112" class="pulse" pathLength="100"/>`);

        const l1 = [
            {
                x: c1,
                y: 86,
                h: 54,
                t: "Microphone",
                s: "ASR (speech.cpp)",
                cls: "card",
                pL: [[112, "p-audio"]],
                pR: [[112, "p-text"]],
            },
            { x: c1, y: 156, h: 54, t: "Text input", s: "Quick Chat", cls: "card", pR: [[182, "p-text"]] },
            {
                x: c2,
                y: 86,
                h: 54,
                t: "Translation",
                s: "Local / API",
                cls: "card-focal",
                pL: [
                    [112, "p-text"],
                    [130, "p-text"],
                ],
                pR: [[112, "p-text"]],
                pB: [[c2 + cw / 2, "p-text"]],
            },
            {
                x: c2,
                y: 160,
                h: 50,
                t: "TTS",
                s: "speech.cpp",
                cls: "card",
                pT: [[c2 + cw / 2, "p-text"]],
                pR: [[184, "p-speech"]],
            },
            {
                x: c2,
                y: 222,
                h: 50,
                t: "Voice changer",
                s: "RVC (Audio)",
                cls: "card",
                pL: [[248, "p-audio"]],
                pR: [[248, "p-audio"]],
            },
            { x: c3, y: 86, h: 54, t: "VRChat chat", s: "OSC · Log", cls: "card-out", pL: [[112, "p-text"]] },
            {
                x: c3,
                y: 160,
                h: 64,
                t: "Virtual mic",
                s: "VRChat · Calls",
                cls: "card-out",
                pL: [
                    [184, "p-speech"],
                    [206, "p-audio"],
                ],
            },
        ];
        for (const n of l1) {
            parts.push(`<rect x="${n.x}" y="${n.y}" width="${cw}" height="${n.h}" rx="8" class="${n.cls}"/>`);
            for (const [py, cls] of n.pL ?? []) parts.push(`<circle cx="${n.x}" cy="${py}" r="3.5" class="${cls}"/>`);
            for (const [py, cls] of n.pR ?? [])
                parts.push(`<circle cx="${n.x + cw}" cy="${py}" r="3.5" class="${cls}"/>`);
            for (const [px, cls] of n.pT ?? []) parts.push(`<circle cx="${px}" cy="${n.y}" r="3.5" class="${cls}"/>`);
            for (const [px, cls] of n.pB ?? [])
                parts.push(`<circle cx="${px}" cy="${n.y + n.h}" r="3.5" class="${cls}"/>`);
            parts.push(
                `<text x="${n.x + 11}" y="${n.y + 23}" font-size="14.5" font-weight="600" class="fg">${esc(n.t)}</text>`,
            );
            parts.push(`<text x="${n.x + 11}" y="${n.y + 42}" font-size="14" class="muted">${esc(n.s)}</text>`);
        }

        parts.push(`<line x1="20" y1="292" x2="${w - 20}" y2="292" class="rule-dash"/>`);
        parts.push(`<text x="28" y="316" font-size="14.5" font-weight="600" class="accent">From others to you</text>`);

        parts.push(
            `<path d="M${c1 + cw + 4} 356 C${c2 - 14} 356, ${c2 - 14} 378, ${c2 - 9} 378" class="w-text"/>${arrowHead(c2 - 4, 378, "right", "p-text")}`,
        );
        parts.push(
            `<path d="M${c1 + cw + 4} 418 C${c2 - 14} 418, ${c2 - 14} 396, ${c2 - 9} 396" class="w-text"/>${arrowHead(c2 - 4, 396, "right", "p-text")}`,
        );
        parts.push(
            `<path d="M${c2 + cw + 4} 387 L${c3 - 9} 387" class="w-text"/>${arrowHead(c3 - 4, 387, "right", "p-text")}`,
        );
        parts.push(`<path d="M${c2 + cw + 4} 387 L${c3 - 9} 387" class="pulse pulse-d1" pathLength="100"/>`);

        const l2 = [
            { x: c1, y: 330, h: 54, t: "Speaker audio", s: "ASR (speech.cpp)", cls: "card", pR: [[356, "p-text"]] },
            { x: c1, y: 392, h: 54, t: "Chat reading", s: "OCR", cls: "card", pR: [[418, "p-text"]] },
            {
                x: c2,
                y: 358,
                h: 58,
                t: "Translation",
                s: "Local / API",
                cls: "card-focal",
                pL: [
                    [378, "p-text"],
                    [396, "p-text"],
                ],
                pR: [[387, "p-text"]],
            },
            { x: c3, y: 358, h: 58, t: "Caption overlay", s: "VR · Desktop", cls: "card-out", pL: [[387, "p-text"]] },
        ];
        for (const n of l2) {
            parts.push(`<rect x="${n.x}" y="${n.y}" width="${cw}" height="${n.h}" rx="8" class="${n.cls}"/>`);
            for (const [py, cls] of n.pL ?? []) parts.push(`<circle cx="${n.x}" cy="${py}" r="3.5" class="${cls}"/>`);
            for (const [py, cls] of n.pR ?? [])
                parts.push(`<circle cx="${n.x + cw}" cy="${py}" r="3.5" class="${cls}"/>`);
            parts.push(
                `<text x="${n.x + 11}" y="${n.y + 24}" font-size="14.5" font-weight="600" class="fg">${esc(n.t)}</text>`,
            );
            parts.push(`<text x="${n.x + 11}" y="${n.y + 43}" font-size="14" class="muted">${esc(n.s)}</text>`);
        }

        parts.push(`<rect x="20" y="468" width="${w - 40}" height="56" rx="8" class="card-plugin"/>`);
        parts.push(
            `<text x="${w / 2}" y="492" text-anchor="middle" font-size="14" font-weight="600" class="accent">+ Plugins extend the workflow</text>`,
        );
        parts.push(
            `<text x="${w / 2}" y="513" text-anchor="middle" font-size="14" class="sec">Text, inputs, events, actions and audio workers</text>`,
        );
        return wrapSvg(w, h, p, parts.join(""), { gridId: `wf-${w}-${theme}` });
    }

    // compact (460px) and narrow (324px): clean top-to-bottom stages with 2-up sibling cards
    const isNarrow = w === 324;
    const pad = isNarrow ? 14 : 18;
    const gap = isNarrow ? 10 : 12;
    const fullW = w - pad * 2;
    const halfW = (fullW - gap) / 2;
    const fs = isNarrow ? 14 : 15;
    const fsSub = isNarrow ? 14 : 15;
    const cardH = isNarrow ? 54 : 56;
    const h = isNarrow ? 656 : 676;
    const midX = w / 2;

    parts.push(`<text x="${pad}" y="32" font-size="${fs + 2}" font-weight="700" class="fg">Default workflow</text>`);
    // Compact legend on second header line
    parts.push(
        `<circle cx="${pad + 5}" cy="52" r="4" class="p-audio"/><text x="${pad + 15}" y="57" font-size="${fs}" class="sec">Audio</text>`,
    );
    parts.push(
        `<circle cx="${pad + (isNarrow ? 82 : 96)}" cy="52" r="4" class="p-text"/><text x="${pad + (isNarrow ? 92 : 106)}" y="57" font-size="${fs}" class="sec">Text</text>`,
    );
    parts.push(
        `<line x1="${pad + (isNarrow ? 148 : 172)}" y1="52" x2="${pad + (isNarrow ? 168 : 194)}" y2="52" class="w-speech"/><text x="${pad + (isNarrow ? 176 : 202)}" y="57" font-size="${fs}" class="sec">Speech</text>`,
    );
    parts.push(`<line x1="${pad}" y1="70" x2="${w - pad}" y2="70" class="rule"/>`);

    // Lane 1
    let y = 94;
    parts.push(
        `<text x="${pad}" y="${y}" font-size="${fs}" font-weight="600" class="accent">From you to others</text>`,
    );
    y += 12;

    // Row 1: Mic + Text input
    const leftX = pad;
    const rightX = pad + halfW + gap;
    parts.push(`<rect x="${leftX}" y="${y}" width="${halfW}" height="${cardH}" rx="8" class="card"/>`);
    parts.push(`<text x="${leftX + 10}" y="${y + 23}" font-size="${fs}" font-weight="600" class="fg">Mic → ASR</text>`);
    parts.push(`<text x="${leftX + 10}" y="${y + 43}" font-size="${fsSub}" class="muted">speech.cpp</text>`);

    parts.push(`<rect x="${rightX}" y="${y}" width="${halfW}" height="${cardH}" rx="8" class="card"/>`);
    parts.push(
        `<text x="${rightX + 10}" y="${y + 23}" font-size="${fs}" font-weight="600" class="fg">Text input</text>`,
    );
    parts.push(`<text x="${rightX + 10}" y="${y + 43}" font-size="${fsSub}" class="muted">Quick Chat</text>`);

    // Down arrows to Translation
    const row1Bottom = y + cardH;
    y = row1Bottom + 20;
    parts.push(
        `<path d="M${r(leftX + halfW / 2)} ${row1Bottom} L${r(leftX + halfW / 2)} ${y - 4}" class="w-text"/>${arrowHead(leftX + halfW / 2, y - 1, "down", "p-text")}`,
    );
    parts.push(
        `<path d="M${r(rightX + halfW / 2)} ${row1Bottom} L${r(rightX + halfW / 2)} ${y - 4}" class="w-text"/>${arrowHead(rightX + halfW / 2, y - 1, "down", "p-text")}`,
    );

    // Row 2: Translation (full width focal)
    const trH = 44;
    parts.push(`<rect x="${leftX}" y="${y}" width="${fullW}" height="${trH}" rx="8" class="card-focal"/>`);
    parts.push(
        `<text x="${midX}" y="${y + 27}" text-anchor="middle" font-size="${fs}" font-weight="600" class="fg">Translation (Local / API)</text>`,
    );

    // Down arrows to Outputs
    const row2Bottom = y + trH;
    y = row2Bottom + 20;
    parts.push(
        `<path d="M${r(leftX + halfW / 2)} ${row2Bottom} L${r(leftX + halfW / 2)} ${y - 4}" class="w-text"/>${arrowHead(leftX + halfW / 2, y - 1, "down", "p-text")}`,
    );
    parts.push(
        `<path d="M${r(rightX + halfW / 2)} ${row2Bottom} L${r(rightX + halfW / 2)} ${y - 4}" class="w-speech"/>${arrowHead(rightX + halfW / 2, y - 1, "down", "p-speech")}`,
    );

    // Row 3: VRChat chat + TTS / RVC -> Virtual mic
    parts.push(`<rect x="${leftX}" y="${y}" width="${halfW}" height="${cardH}" rx="8" class="card-out"/>`);
    parts.push(
        `<text x="${leftX + 10}" y="${y + 23}" font-size="${fs}" font-weight="600" class="fg">VRChat chat</text>`,
    );
    parts.push(`<text x="${leftX + 10}" y="${y + 43}" font-size="${fsSub}" class="muted">OSC · Log</text>`);

    parts.push(`<rect x="${rightX}" y="${y}" width="${halfW}" height="${cardH}" rx="8" class="card-out"/>`);
    parts.push(
        `<text x="${rightX + 10}" y="${y + 23}" font-size="${fs}" font-weight="600" class="fg">Virtual mic</text>`,
    );
    parts.push(`<text x="${rightX + 10}" y="${y + 43}" font-size="${fsSub}" class="muted">TTS · RVC</text>`);

    // Lane divider
    y += cardH + 18;
    parts.push(`<line x1="${pad}" y1="${y}" x2="${w - pad}" y2="${y}" class="rule-dash"/>`);

    // Lane 2
    y += 24;
    parts.push(
        `<text x="${pad}" y="${y}" font-size="${fs}" font-weight="600" class="accent">From others to you</text>`,
    );
    y += 12;

    // Row 4: Speaker ASR + Chat reading OCR
    parts.push(`<rect x="${leftX}" y="${y}" width="${halfW}" height="${cardH}" rx="8" class="card"/>`);
    parts.push(
        `<text x="${leftX + 10}" y="${y + 23}" font-size="${fs}" font-weight="600" class="fg">Speaker ASR</text>`,
    );
    parts.push(`<text x="${leftX + 10}" y="${y + 43}" font-size="${fsSub}" class="muted">speech.cpp</text>`);

    parts.push(`<rect x="${rightX}" y="${y}" width="${halfW}" height="${cardH}" rx="8" class="card"/>`);
    parts.push(
        `<text x="${rightX + 10}" y="${y + 23}" font-size="${fs}" font-weight="600" class="fg">Chat reading</text>`,
    );
    parts.push(`<text x="${rightX + 10}" y="${y + 43}" font-size="${fsSub}" class="muted">OCR</text>`);

    const row4Bottom = y + cardH;
    y = row4Bottom + 20;
    parts.push(
        `<path d="M${r(leftX + halfW / 2)} ${row4Bottom} L${r(leftX + halfW / 2)} ${y - 4}" class="w-text"/>${arrowHead(leftX + halfW / 2, y - 1, "down", "p-text")}`,
    );
    parts.push(
        `<path d="M${r(rightX + halfW / 2)} ${row4Bottom} L${r(rightX + halfW / 2)} ${y - 4}" class="w-text"/>${arrowHead(rightX + halfW / 2, y - 1, "down", "p-text")}`,
    );

    // Row 5: Translation -> Caption overlay
    parts.push(`<rect x="${leftX}" y="${y}" width="${fullW}" height="${cardH}" rx="8" class="card-out"/>`);
    parts.push(
        `<text x="${midX}" y="${y + 23}" text-anchor="middle" font-size="${fs}" font-weight="600" class="fg">Translation → Caption overlay</text>`,
    );
    parts.push(
        `<text x="${midX}" y="${y + 43}" text-anchor="middle" font-size="${fsSub}" class="muted">VR · Desktop</text>`,
    );

    // Plugin footer
    y += cardH + 16;
    parts.push(`<rect x="${leftX}" y="${y}" width="${fullW}" height="52" rx="8" class="card-plugin"/>`);
    parts.push(
        `<text x="${midX}" y="${y + 22}" text-anchor="middle" font-size="${fs}" font-weight="600" class="accent">+ Plugins extend any stage</text>`,
    );
    parts.push(
        `<text x="${midX}" y="${y + 42}" text-anchor="middle" font-size="${fsSub}" class="sec">Text · Inputs · Events · Audio</text>`,
    );

    return wrapSvg(w, h, p, parts.join(""), { gridId: `wf-${w}-${theme}` });
}

// ============================================================================
// Figure 3: voice-routes — Independent OSC chat, TTS and RVC routing
// ============================================================================

function drawVoiceRoutes(w, theme) {
    const p = PALETTES[theme];
    const parts = [];

    if (w === 838 || w === 620) {
        const wide = w === 838;
        const h = wide ? 286 : 302;
        const pad = wide ? 24 : 20;
        const fs = wide ? 14 : 14;
        const fsSub = wide ? 13 : 14;

        parts.push(
            `<text x="${pad}" y="34" font-size="16" font-weight="700" class="fg">Independent voice and text outputs</text>`,
        );
        parts.push(
            `<text x="${w - pad}" y="34" text-anchor="end" font-size="${fsSub}" class="muted">Each path switches on or off separately</text>`,
        );
        parts.push(`<line x1="${pad}" y1="48" x2="${w - pad}" y2="48" class="rule"/>`);

        // 3 horizontal rows (Sources -> Engines -> Destinations)
        const x1 = pad;
        const w1 = wide ? 190 : 142;
        const x2 = wide ? 276 : 188;
        const w2 = wide ? 286 : 236;
        const x3 = wide ? 624 : 450;
        const w3 = wide ? 190 : 150;

        const rows = [
            {
                y: 66,
                src: "Text / Translation",
                srcSub: "Chat or ASR",
                eng: "OSC chat text",
                engSub: "Separate switch",
                dst: "VRChat chatbox",
                dstSub: "Text in world",
                wire1: "w-text",
                port1: "p-text",
                wire2: "w-text",
                port2: "p-text",
                engCls: "card-focal",
            },
            {
                y: 138,
                src: "Text / Translation",
                srcSub: "Confirmed lines",
                eng: "TTS (speech.cpp / VOICEVOX)",
                engSub: wide ? "Irodori-TTS · Qwen3-TTS" : "Irodori · Qwen3",
                dst: "Virtual microphone",
                dstSub: "+ optional monitor",
                wire1: "w-text",
                port1: "p-text",
                wire2: "w-speech",
                port2: "p-speech",
                engCls: "card",
            },
            {
                y: 210,
                src: "Your microphone",
                srcSub: "Live voice",
                eng: "Voice changer (RVC)",
                engSub: "CUDA · DirectML · CPU",
                dst: "Virtual microphone",
                dstSub: "VRChat voice",
                wire1: "w-audio",
                port1: "p-audio",
                wire2: "w-audio",
                port2: "p-audio",
                engCls: "card",
            },
        ];

        const rh = 56;
        for (const row of rows) {
            const cy = row.y + rh / 2;
            // Wires (arrowheads stop cleanly at port circle rim x - 4)
            parts.push(
                `<path d="M${x1 + w1 + 4} ${cy} L${x2 - 9} ${cy}" class="${row.wire1}"/>${arrowHead(x2 - 4, cy, "right", row.port1)}`,
            );
            parts.push(
                `<path d="M${x2 + w2 + 4} ${cy} L${x3 - 9} ${cy}" class="${row.wire2}"/>${arrowHead(x3 - 4, cy, "right", row.port2)}`,
            );

            // Source box
            parts.push(`<rect x="${x1}" y="${row.y}" width="${w1}" height="${rh}" rx="8" class="card"/>`);
            parts.push(`<circle cx="${x1 + w1}" cy="${cy}" r="3.5" class="${row.port1}"/>`);
            parts.push(
                `<text x="${x1 + 12}" y="${row.y + 24}" font-size="${fs}" font-weight="600" class="fg">${esc(row.src)}</text>`,
            );
            parts.push(
                `<text x="${x1 + 12}" y="${row.y + 44}" font-size="${fsSub}" class="muted">${esc(row.srcSub)}</text>`,
            );

            // Engine box
            parts.push(`<rect x="${x2}" y="${row.y}" width="${w2}" height="${rh}" rx="8" class="${row.engCls}"/>`);
            parts.push(`<circle cx="${x2}" cy="${cy}" r="3.5" class="${row.port1}"/>`);
            parts.push(`<circle cx="${x2 + w2}" cy="${cy}" r="3.5" class="${row.port2}"/>`);
            parts.push(
                `<text x="${x2 + 12}" y="${row.y + 24}" font-size="${fs}" font-weight="600" class="fg">${esc(row.eng)}</text>`,
            );
            parts.push(
                `<text x="${x2 + 12}" y="${row.y + 44}" font-size="${fsSub}" class="muted">${esc(row.engSub)}</text>`,
            );

            // Destination box
            parts.push(`<rect x="${x3}" y="${row.y}" width="${w3}" height="${rh}" rx="8" class="card-out"/>`);
            parts.push(`<circle cx="${x3}" cy="${cy}" r="3.5" class="${row.port2}"/>`);
            parts.push(
                `<text x="${x3 + 12}" y="${row.y + 24}" font-size="${fs}" font-weight="600" class="fg">${esc(row.dst)}</text>`,
            );
            parts.push(
                `<text x="${x3 + 12}" y="${row.y + 44}" font-size="${fsSub}" class="muted">${esc(row.dstSub)}</text>`,
            );
        }

        return wrapSvg(w, h, p, parts.join(""), { gridId: `vr-${w}-${theme}` });
    }

    // compact (460px) and narrow (324px): three full-width route strips
    const isNarrow = w === 324;
    const pad = isNarrow ? 14 : 18;
    const fullW = w - pad * 2;
    const fs = isNarrow ? 14 : 15;
    const h = isNarrow ? 346 : 362;

    parts.push(
        `<text x="${pad}" y="32" font-size="${fs + 1.5}" font-weight="700" class="fg">Independent voice &amp; text outputs</text>`,
    );
    parts.push(`<text x="${pad}" y="54" font-size="${fs}" class="muted">Switch each path separately</text>`);
    parts.push(`<line x1="${pad}" y1="68" x2="${w - pad}" y2="68" class="rule"/>`);

    const strips = [
        {
            badge: "OSC chat",
            dot: "p-text",
            route: isNarrow ? "Text → VRChat chatbox" : "Text / Translation → VRChat chatbox",
            note: "Keep speaking in your own voice",
            cls: "card-focal",
        },
        {
            badge: "TTS",
            dot: "p-speech",
            route: isNarrow ? "Text → TTS → Virtual mic" : "Text → speech.cpp / VOICEVOX → Virtual mic",
            note: "Irodori-TTS · Qwen3-TTS · monitor",
            cls: "card",
        },
        {
            badge: "RVC",
            dot: "p-audio",
            route: isNarrow ? "Mic → RVC → Virtual mic" : "Microphone → RVC → Virtual mic",
            note: "CUDA · DirectML · CPU",
            cls: "card",
        },
    ];

    let y = 82;
    const sh = isNarrow ? 76 : 80;
    for (const s of strips) {
        parts.push(`<rect x="${pad}" y="${y}" width="${fullW}" height="${sh}" rx="8" class="${s.cls}"/>`);
        parts.push(`<circle cx="${pad + 14}" cy="${y + 22}" r="4.5" class="${s.dot}"/>`);
        parts.push(
            `<text x="${pad + 26}" y="${y + 27}" font-size="${fs}" font-weight="700" class="accent">${esc(s.badge)}</text>`,
        );
        parts.push(
            `<text x="${pad + 12}" y="${y + 49}" font-size="${fs}" font-weight="600" class="fg">${esc(s.route)}</text>`,
        );
        parts.push(`<text x="${pad + 12}" y="${y + 68}" font-size="${fs}" class="muted">${esc(s.note)}</text>`);
        y += sh + 12;
    }

    return wrapSvg(w, h, p, parts.join(""), { gridId: `vr-${w}-${theme}` });
}

// ============================================================================
// Figure 4: idle-memory — Theme-aware, responsive linear bar chart
// ============================================================================

function drawIdleMemory(w, theme) {
    const p = PALETTES[theme];
    const parts = [];
    const { title, subtitle, maxValue, rows } = IDLE_MEMORY_DATA;

    if (w === 838 || w === 620) {
        const wide = w === 838;
        const h = 336;
        const pad = wide ? 26 : 20;
        const labelW = wide ? 236 : 204;
        const valW = wide ? 104 : 96;
        const barX = pad + labelW;
        const barMaxW = w - pad * 2 - labelW - valW - 14;
        const fs = wide ? 15 : 14;

        parts.push(`<text x="${pad}" y="36" font-size="18" font-weight="700" class="fg">${esc(title)}</text>`);
        parts.push(
            `<text x="${w - pad}" y="36" text-anchor="end" font-size="${wide ? 13.5 : 14}" class="muted">${esc(subtitle)}</text>`,
        );
        parts.push(`<line x1="${pad}" y1="52" x2="${w - pad}" y2="52" class="rule"/>`);

        // Linear gridlines (0, 200, 400, 600 MiB)
        const chartTop = 68;
        const rowStep = 38;
        const chartBottom = chartTop + rows.length * rowStep - 6;
        for (const tick of [0, 200, 400, 600]) {
            const tx = r(barX + (tick / maxValue) * barMaxW);
            parts.push(`<line x1="${tx}" y1="${chartTop - 4}" x2="${tx}" y2="${chartBottom}" class="rule-dash"/>`);
            parts.push(
                `<text x="${tx}" y="${chartBottom + 20}" text-anchor="middle" font-size="${wide ? 13 : 14}" class="muted">${tick}</text>`,
            );
        }
        parts.push(
            `<text x="${w - pad}" y="${chartBottom + 20}" text-anchor="end" font-size="${wide ? 13 : 14}" class="muted">MiB (lower is less)</text>`,
        );

        rows.forEach((row, i) => {
            const y = chartTop + i * rowStep;
            const bw = Math.max(4, r((row.value / maxValue) * barMaxW));
            const textCls = row.highlight ? "accent" : "fg";
            const weight = row.highlight ? "700" : "500";
            const barCls = row.highlight ? "bar-hi" : "bar-other";

            parts.push(
                `<text x="${pad}" y="${y + 19}" font-size="${fs}" font-weight="${weight}" class="${textCls}">${esc(row.app)}</text>`,
            );
            parts.push(`<rect x="${barX}" y="${y + 6}" width="${barMaxW}" height="16" rx="4" class="bar-track"/>`);
            parts.push(`<rect x="${barX}" y="${y + 6}" width="${bw}" height="16" rx="4" class="${barCls}"/>`);
            parts.push(
                `<text x="${w - pad}" y="${y + 19}" text-anchor="end" font-size="${fs}" font-weight="${weight}" class="${textCls}">${row.value.toFixed(2)} MiB</text>`,
            );
        });

        return wrapSvg(w, h, p, parts.join(""), { gridId: `mem-${w}-${theme}` });
    }

    // compact (460px) and narrow (324px): label + value above full-width bar
    const isNarrow = w === 324;
    const pad = isNarrow ? 14 : 18;
    const barW = w - pad * 2;
    const fs = isNarrow ? 14 : 15;
    const rowStep = isNarrow ? 54 : 56;
    const headerH = 74;
    const h = headerH + rows.length * rowStep + 26;

    parts.push(`<text x="${pad}" y="32" font-size="${fs + 2}" font-weight="700" class="fg">${esc(title)}</text>`);
    parts.push(`<text x="${pad}" y="54" font-size="${fs}" class="muted">Median working set · Dec 26, 2026</text>`);
    parts.push(`<line x1="${pad}" y1="68" x2="${w - pad}" y2="68" class="rule"/>`);

    rows.forEach((row, i) => {
        const y = headerH + 10 + i * rowStep;
        const bw = Math.max(4, r((row.value / maxValue) * barW));
        const textCls = row.highlight ? "accent" : "fg";
        const weight = row.highlight ? "700" : "500";
        const barCls = row.highlight ? "bar-hi" : "bar-other";

        parts.push(
            `<text x="${pad}" y="${y + 16}" font-size="${fs}" font-weight="${weight}" class="${textCls}">${esc(row.app)}</text>`,
        );
        parts.push(
            `<text x="${w - pad}" y="${y + 16}" text-anchor="end" font-size="${fs}" font-weight="${weight}" class="${textCls}">${row.value.toFixed(2)} MiB</text>`,
        );
        parts.push(`<rect x="${pad}" y="${y + 26}" width="${barW}" height="14" rx="4" class="bar-track"/>`);
        parts.push(`<rect x="${pad}" y="${y + 26}" width="${bw}" height="14" rx="4" class="${barCls}"/>`);
    });

    parts.push(`<text x="${pad}" y="${h - 10}" font-size="${fs}" class="muted">Linear scale (0–678.77 MiB)</text>`);
    return wrapSvg(w, h, p, parts.join(""), { gridId: `mem-${w}-${theme}` });
}

// ============================================================================
// Build all figures + write draw-readme.config.json
// ============================================================================

function main() {
    verifyPalettes();
    const brand = loadBrandPaths();

    mkdirSync(OUT_DIR, { recursive: true });
    for (const name of readdirSync(OUT_DIR)) {
        if (name !== "hide.svg") rmSync(resolve(OUT_DIR, name));
    }

    const defs = [
        {
            name: "hero",
            draw: (w, theme) => drawHero(w, theme, brand),
            alt: `ASTAROT — ${BRAND_SUBTITLE}. Node graph pipeline connecting audio and text inputs through ASR, translation and OCR to captions, TTS, RVC and extensible plugins.`,
        },
        {
            name: "workflow",
            draw: (w, theme) => drawWorkflow(w, theme),
            alt: "ASTAROT default workflow diagram. From you to others: Microphone through speech.cpp ASR and Text input merge into Translation, outputting to VRChat chat (OSC and log) and TTS into Virtual mic; Microphone also routes through RVC Voice changer into Virtual mic. From others to you: Speaker audio through speech.cpp ASR and Chat reading (OCR) merge into Translation and Caption overlay (VR and Desktop). Plugins can extend text, inputs, events, actions and audio workers.",
        },
        {
            name: "voice-routes",
            draw: (w, theme) => drawVoiceRoutes(w, theme),
            alt: "Independent voice and text outputs in ASTAROT. Each path switches on or off separately: Text or translation to OSC chat text in VRChat chatbox; Text or translation through TTS (speech.cpp with Irodori-TTS or Qwen3-TTS, or VOICEVOX) to Virtual microphone with optional monitor; and Your microphone through Voice changer (RVC on CUDA, DirectML or CPU) to Virtual microphone.",
        },
        {
            name: "idle-memory",
            draw: (w, theme) => drawIdleMemory(w, theme),
            alt: "Median idle working set on Windows (Dec 26, 2026) · ASTAROT 0.10.0: 113.17 MiB · VRCLT 2.2.2: 141.89 MiB · TTS Voice Wizard 1.8.0.2: 167.28 MiB · Kikitan Translator 2.0.2: 578.65 MiB · VRCTextboxSTT 2.1.5: 652.29 MiB · VRCT 4.0.0: 678.77 MiB",
        },
    ];

    const figures = {};
    let count = 0;

    for (const fig of defs) {
        figures[fig.name] = { alt: fig.alt };
        for (const theme of ["light", "dark"]) {
            for (const tier of TIERS) {
                const file = `${fig.name}${tier.suffix}-${theme}.svg`;
                const svg = fig.draw(tier.width, theme);
                writeFileSync(resolve(OUT_DIR, file), svg, "utf8");
                count += 1;
            }
        }
    }

    const config = {
        figures,
    };
    writeFileSync(CONFIG_PATH, `${JSON.stringify(config, null, 2)}\n`, "utf8");
    console.log(
        `Contrast checks passed. Wrote ${count} SVG files to assets/readme/ and updated draw-readme.config.json.`,
    );
}

main();
