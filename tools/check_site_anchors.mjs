// Checks that every link to a heading in the built user guide finds that heading, and that the
// pages and headings opened from outside the site are built.
//
//   node tools/check_site_anchors.mjs site/dist
//
// A link to a missing #heading on a page that exists does not fail the build: the reader lands at
// the top of the page. This reads every page, collects its ids, and looks up every same-site link
// with a #fragment. Released apps, the READMEs and SUPPORT.md open some pages and headings
// directly (OUTSIDE below); they must stay where they are whatever the site is built with.
// Exits 1 and lists the links whose heading is missing.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const dist = resolve(process.argv[2] ?? join(root, "site/dist"));
const ORIGIN = "https://kein5.github.io";
const BASE = "/astarot/";

const walk = (dir) =>
    readdirSync(dir).flatMap((name) => {
        const path = join(dir, name);
        return statSync(path).isDirectory() ? walk(path) : [path];
    });
const failures = [];
const pages = new Map();
for (const file of walk(dist).filter((path) => path.endsWith(".html"))) {
    const html = readFileSync(file, "utf8");
    const page = relative(dist, file).split("\\").join("/");
    const ids = new Set();
    for (const [, id] of html.matchAll(/\sid="([^"]+)"/g)) {
        if (ids.has(id)) failures.push(`${page}: duplicate id "${id}"`);
        ids.add(id);
    }
    pages.set(page, { html, ids });
}

const pageFor = (path) => {
    try {
        path = decodeURI(path);
    } catch {
        // A malformed escape can be part of a literal file name.
    }
    let target = path.slice(BASE.length);
    if (target === "" || target.endsWith("/")) target += "index";
    return target.endsWith(".html") ? target : `${target}.html`;
};

let checked = 0;
for (const [from, { html }] of pages) {
    for (const [, href] of html.matchAll(/<a(?=\s)[^>]*\shref="([^"]*#[^"]+)"/g)) {
        const hash = href.indexOf("#");
        const fragment = href.slice(hash + 1);
        const url = href.slice(0, hash);
        // Resolve dot segments as the browser does, including a final "." or ".." directory.
        const link = URL.parse(url, ORIGIN + BASE + from);
        if (link?.origin !== ORIGIN || !link.pathname.startsWith(BASE)) continue;
        const target = url && !url.startsWith("?") ? pageFor(link.pathname) : from;
        const page = pages.get(target);
        if (!page) continue; // A missing page fails the site build itself (dead link check).
        checked++;
        if (page.ids.has(fragment)) continue;
        let id;
        try {
            id = decodeURIComponent(fragment);
        } catch {
            id = fragment;
        }
        if (!page.ids.has(id)) failures.push(`${from}: #${id} is not a heading in ${target}`);
    }
}
// Keep links from released apps, README.md, docs/readmes/README.ja.md and SUPPORT.md working.
const OUTSIDE = {
    "index.html": [],
    "guide/tasks.html": [],
    "guide/install.html": [],
    "guide/code-signing.html": [],
    "guide/troubleshooting.html": [],
    "guide/first-setup.html": [],
    "guide/custom-models.html": ["tts", "asr", "whisper-server", "rvc", "seed-vc", "translation"],
    "guide/requirements.html": [],
    "guide/support.html": [],
};
for (const locale of ["ja", "en"]) {
    for (const [page, headings] of Object.entries(OUTSIDE)) {
        const built = pages.get(`${locale}/${page}`);
        if (!built) {
            failures.push(`${locale}/${page} is opened from outside the site but not built`);
            continue;
        }
        for (const id of headings) {
            checked++;
            if (!built.ids.has(id))
                failures.push(`${locale}/${page}: #${id} is opened from outside the site but is not a heading`);
        }
    }
    // Check the rendered sidebar, since the locale-prefixed links are generated from shared data.
    const from = `${locale}/guide/first-setup.html`;
    const html = pages.get(from)?.html ?? "";
    const sidebar = new Set();
    for (const [, attrs] of html.matchAll(/<a\s([^>]+)>/g)) {
        const classes = attrs.match(/(?:^|\s)class="([^"]*)"/)?.[1].split(/\s+/) ?? [];
        if (classes.includes("rp-sidebar-item")) sidebar.add(attrs.match(/(?:^|\s)href="([^"]+)"/)?.[1]);
    }
    for (const page of pages.keys()) {
        if (!page.startsWith(`${locale}/guide/`) && !page.startsWith(`${locale}/features/`)) continue;
        const href = BASE + page.slice(0, -".html".length);
        if (!sidebar.has(href)) failures.push(`${from}: sidebar does not link to ${href}`);
    }
}

for (const failure of [...new Set(failures)]) console.error(failure);
if (failures.length) process.exit(1);
console.log(`anchors ok (${checked} links)`);
