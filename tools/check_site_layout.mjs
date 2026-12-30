// Checks that the built home pages render without horizontal overflow or crushed text columns
// across desktop, tablet and mobile widths.
//
//   node tools/check_site_layout.mjs site/dist
//
// Uses Node.js built-ins and a local Chromium/Chrome binary via the Chrome DevTools Protocol
// (no extra npm packages). Covers both matched-OS and unsupported-OS / offline DownloadButton
// fallback notes, which expand wrapping flex rows and previously collapsed a 1fr grid track.
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { homedir, tmpdir } from "node:os";
import { extname, join, relative, resolve, sep } from "node:path";

const root = resolve(import.meta.dirname, "..");
const dist = resolve(process.argv[2] ?? join(root, "site/dist"));
const BASE = "/astarot";
const WIDTHS = [390, 768, 1024, 1180, 1280, 1440];
const LOCALES = ["ja", "en"];

const PROFILES = [
    {
        name: "ipad-unsupported",
        userAgent:
            "Mozilla/5.0 (iPad; CPU OS 17_4 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.4 Mobile/15E148 Safari/604.1",
        offline: false,
        expectedReadyKind: "unsupported",
    },
    {
        name: "linux-matched",
        userAgent:
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        offline: false,
        expectedReadyKind: "matched",
    },
    {
        name: "desktop-offline",
        userAgent:
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        offline: true,
        expectedReadyKind: "failed",
    },
];

const FAKE_RELEASE = JSON.stringify({
    tag_name: "v0.11.0",
    html_url: "https://github.com/kein5/astarot/releases/tag/v0.11.0",
    assets: [
        {
            name: "ASTAROT_0.11.0_x64-setup.exe",
            browser_download_url:
                "https://github.com/kein5/astarot/releases/download/v0.11.0/ASTAROT_0.11.0_x64-setup.exe",
            size: 120_000_000,
        },
        {
            name: "ASTAROT_0.11.0_amd64.AppImage",
            browser_download_url:
                "https://github.com/kein5/astarot/releases/download/v0.11.0/ASTAROT_0.11.0_amd64.AppImage",
            size: 130_000_000,
        },
        {
            name: "ASTAROT_0.11.0_amd64.deb",
            browser_download_url: "https://github.com/kein5/astarot/releases/download/v0.11.0/ASTAROT_0.11.0_amd64.deb",
            size: 125_000_000,
        },
    ],
});

const MIME = {
    ".html": "text/html; charset=utf-8",
    ".js": "application/javascript; charset=utf-8",
    ".mjs": "application/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".webp": "image/webp",
    ".jpg": "image/jpeg",
    ".json": "application/json",
    ".woff2": "font/woff2",
};

function findBrowser() {
    for (const envVar of ["CHROME_PATH", "CHROMIUM_PATH"]) {
        const candidate = process.env[envVar];
        if (candidate && existsSync(candidate)) return candidate;
    }
    const commands = ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"];
    for (const cmd of commands) {
        const res = spawnSync("which", [cmd], { encoding: "utf8" });
        const found = res.stdout?.trim();
        if (res.status === 0 && found && existsSync(found)) return found;
    }
    const macApp = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
    if (existsSync(macApp)) return macApp;

    const pwCache = join(homedir(), ".cache", "ms-playwright");
    if (existsSync(pwCache)) {
        const dirs = readdirSync(pwCache)
            .filter((name) => /^chromium-\d+$/.test(name))
            .sort()
            .reverse();
        for (const dir of dirs) {
            for (const rel of ["chrome-linux/chrome", "chrome-linux64/chrome"]) {
                const bin = join(pwCache, dir, rel);
                if (existsSync(bin)) return bin;
            }
        }
    }
    return null;
}

function indexDistFiles(rootDir) {
    const map = new Map();
    for (const entry of readdirSync(rootDir, { recursive: true, withFileTypes: true })) {
        if (!entry.isFile()) continue;
        const parent = entry.parentPath ?? entry.path;
        const abs = join(parent, entry.name);
        const rel = `/${relative(rootDir, abs).split(sep).join("/")}`;
        map.set(rel, abs);
        if (rel.endsWith("/index.html")) {
            const dirRel = rel.slice(0, -"index.html".length);
            map.set(dirRel, abs);
            if (dirRel.length > 1) map.set(dirRel.slice(0, -1), abs);
        }
    }
    return map;
}

function startStaticServer() {
    const fileMap = indexDistFiles(dist);
    const server = createServer((req, res) => {
        const rawPath = (req.url ?? "/").split("?")[0];
        let rel;
        try {
            rel = decodeURIComponent(rawPath);
        } catch {
            res.writeHead(400);
            res.end();
            return;
        }
        if (rel === BASE || rel.startsWith(`${BASE}/`)) {
            rel = rel.slice(BASE.length) || "/";
        }
        const filePath = fileMap.get(rel);
        if (!filePath) {
            res.writeHead(404);
            res.end("Not found");
            return;
        }
        res.writeHead(200, { "Content-Type": MIME[extname(filePath)] ?? "application/octet-stream" });
        res.end(readFileSync(filePath));
    });
    return new Promise((resolveServer, reject) => {
        server.on("error", reject);
        server.listen(0, "127.0.0.1", () => {
            const addr = server.address();
            resolveServer({ server, port: addr.port });
        });
    });
}

async function launchBrowser(browserPath) {
    const userDataDir = mkdtempSync(join(tmpdir(), "astarot-site-layout-"));
    const child = spawn(
        browserPath,
        [
            "--headless=new",
            "--no-sandbox",
            "--disable-gpu",
            "--disable-dev-shm-usage",
            "--disable-background-networking",
            "--remote-debugging-port=0",
            `--user-data-dir=${userDataDir}`,
            "about:blank",
        ],
        { stdio: ["ignore", "pipe", "pipe"] },
    );

    let cleaned = false;
    const cleanup = () => {
        if (cleaned) return;
        cleaned = true;
        if (child.exitCode === null && !child.killed) child.kill("SIGTERM");
        rmSync(userDataDir, { recursive: true, force: true });
    };

    try {
        const wsUrl = await new Promise((resolveUrl, reject) => {
            let stderr = "";
            const timeout = setTimeout(() => {
                reject(new Error(`Browser did not expose DevTools endpoint in time:\n${stderr}`));
            }, 15_000);

            const onData = (chunk) => {
                stderr += chunk.toString("utf8");
                const match = stderr.match(/DevTools listening on (ws:\/\/[^\s]+)/);
                if (match) {
                    clearTimeout(timeout);
                    resolveUrl(match[1]);
                }
            };
            child.stderr.on("data", onData);
            child.on("error", (err) => {
                clearTimeout(timeout);
                reject(err);
            });
            child.on("exit", (code) => {
                clearTimeout(timeout);
                reject(new Error(`Browser exited early (code ${code}):\n${stderr}`));
            });
        });
        return { wsUrl, cleanup };
    } catch (err) {
        cleanup();
        throw err;
    }
}

class CdpClient {
    #ws;
    #nextId = 1;
    #pending = new Map();
    #listeners = new Map();
    #waiters = new Set();
    #closedError = null;

    constructor(ws) {
        this.#ws = ws;
        const failAll = (err) => {
            if (this.#closedError) return;
            this.#closedError = err;
            for (const entry of this.#pending.values()) {
                clearTimeout(entry.timer);
                entry.reject(err);
            }
            this.#pending.clear();
            for (const rejectWaiter of this.#waiters) rejectWaiter(err);
            this.#waiters.clear();
        };

        ws.addEventListener("close", () => failAll(new Error("CDP WebSocket closed unexpectedly")));
        ws.addEventListener("error", () => failAll(new Error("CDP WebSocket error")));
        ws.addEventListener("message", (event) => {
            const msg = JSON.parse(
                typeof event.data === "string" ? event.data : Buffer.from(event.data).toString("utf8"),
            );
            if (msg.id) {
                const entry = this.#pending.get(msg.id);
                if (!entry) return;
                this.#pending.delete(msg.id);
                clearTimeout(entry.timer);
                if (msg.error) entry.reject(new Error(`${msg.error.message} (${msg.error.code})`));
                else entry.resolve(msg.result);
            } else if (msg.method) {
                const handlers = this.#listeners.get(msg.method);
                if (handlers) {
                    for (const fn of handlers) fn(msg.params, msg.sessionId);
                }
            }
        });
    }

    static async connect(wsUrl) {
        const ws = new WebSocket(wsUrl);
        await new Promise((resolveOpen, reject) => {
            const timer = setTimeout(() => reject(new Error(`Timed out opening WebSocket: ${wsUrl}`)), 15_000);
            ws.addEventListener(
                "open",
                () => {
                    clearTimeout(timer);
                    resolveOpen();
                },
                { once: true },
            );
            ws.addEventListener(
                "error",
                () => {
                    clearTimeout(timer);
                    reject(new Error(`Failed to open WebSocket: ${wsUrl}`));
                },
                { once: true },
            );
        });
        return new CdpClient(ws);
    }

    send(method, params = {}, sessionId = undefined, timeoutMs = 15_000) {
        if (this.#closedError) return Promise.reject(this.#closedError);
        const id = this.#nextId++;
        const payload = sessionId ? { id, method, params, sessionId } : { id, method, params };
        return new Promise((resolveCmd, reject) => {
            const timer = setTimeout(() => {
                this.#pending.delete(id);
                reject(new Error(`CDP command timed out (${method})`));
            }, timeoutMs);
            this.#pending.set(id, { resolve: resolveCmd, reject, timer });
            this.#ws.send(JSON.stringify(payload));
        });
    }

    waitForEvent(method, sessionId, timeoutMs = 15_000) {
        if (this.#closedError) return Promise.reject(this.#closedError);
        return new Promise((resolveEvent, reject) => {
            const onDisconnect = (err) => {
                cleanupWaiter();
                reject(err);
            };
            const timer = setTimeout(() => {
                cleanupWaiter();
                reject(new Error(`Timed out waiting for CDP event (${method})`));
            }, timeoutMs);
            const off = this.on(method, (params, sid) => {
                if (sid === sessionId) {
                    cleanupWaiter();
                    resolveEvent(params);
                }
            });
            const cleanupWaiter = () => {
                clearTimeout(timer);
                off();
                this.#waiters.delete(onDisconnect);
            };
            this.#waiters.add(onDisconnect);
        });
    }

    on(method, fn) {
        if (!this.#listeners.has(method)) this.#listeners.set(method, new Set());
        this.#listeners.get(method).add(fn);
        return () => this.#listeners.get(method)?.delete(fn);
    }

    close() {
        this.#ws.close();
    }
}

const AUDIT_EXPRESSION = `(async () => {
  // Wait for the resized page to lay out its text before comparing consecutive frames.
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
  await frame();
  await document.fonts.ready;
  const cards = [...document.querySelectorAll("main article")];
  const geometry = () => JSON.stringify(cards.map(card => card.getBoundingClientRect()));
  const deadline = performance.now() + 3000;
  let previous = geometry();
  for (;;) {
    await frame();
    const current = geometry();
    if (previous === current) break;
    if (performance.now() >= deadline) throw new Error("home card layout did not settle");
    previous = current;
  }
  const issues = [];
  const docOverflow = document.documentElement.scrollWidth - document.documentElement.clientWidth;
  if (docOverflow > 1) {
    issues.push("page horizontal overflow " + docOverflow + "px");
  }

  const isHidden = (el) => {
    let cur = el;
    while (cur && cur !== document.body) {
      if (cur.hidden) return true;
      const st = getComputedStyle(cur);
      if (st.display === "none" || st.visibility === "hidden") return true;
      cur = cur.parentElement;
    }
    return false;
  };

  const mainEl = document.querySelector("main");
  if (!mainEl || isHidden(mainEl)) {
    issues.push("missing or hidden main element");
  } else {
    const mr = mainEl.getBoundingClientRect();
    if (mr.width < 200 || mr.height < 400) {
      issues.push("main collapsed (" + Math.round(mr.width) + "x" + Math.round(mr.height) + ")");
    }
  }

  const h1 = document.querySelector("main h1");
  if (!h1 || isHidden(h1)) {
    issues.push("missing or hidden main h1");
  } else {
    const hr = h1.getBoundingClientRect();
    if (hr.width < 120 || hr.height < 20) {
      issues.push("main h1 collapsed (" + Math.round(hr.width) + "x" + Math.round(hr.height) + ")");
    }
  }

  const groups = { pillar: 3, pluginCard: 7, stepCard: 3 };
  for (const [group, expected] of Object.entries(groups)) {
    const matches = cards.filter(card => [...card.classList].some(name => name.startsWith(group + "-")));
    if (matches.length !== expected) issues.push(group + ": expected " + expected + ", found " + matches.length);
  }
  for (const article of cards) {
    const kinds = Object.keys(groups).filter(group => [...article.classList].some(name => name.startsWith(group + "-")));
    if (kinds.length !== 1) issues.push("ambiguous or unknown home card: " + article.className);
    const rect = article.getBoundingClientRect();
    if (isHidden(article) || rect.width < 120 || rect.height < 40) {
      issues.push("missing or collapsed card: " + article.textContent.trim().slice(0, 40));
    }
  }
  const total = Object.values(groups).reduce((a, b) => a + b, 0);
  if (cards.length !== total) issues.push("expected " + total + " home articles, got " + cards.length);

  const selectors = [
    "main h1",
    "main h2",
    "main h3",
    "main p",
    "main article",
    "[class*='heroBadge-']",
    "[class*='flowNote-']",
    "[class*='pluginTrust-']",
    "[class*='stepCard-']",
    "footer.site-footer p"
  ].join(", ");

  let measured = 0;
  for (const el of document.querySelectorAll(selectors)) {
    if (isHidden(el)) continue;
    const text = (el.textContent || "").trim();
    if (!text) continue;
    measured++;
    const rect = el.getBoundingClientRect();
    const tag = el.tagName.toLowerCase();
    const label = tag + (el.className ? "." + String(el.className).split(" ")[0] : "");
    const w = Math.round(rect.width);
    const h = Math.round(rect.height);

    if (rect.width < 120 && text.length >= 6) {
      issues.push("crushed " + label + " (" + w + "x" + h + "): " + JSON.stringify(text.slice(0, 24)));
      continue;
    }
    if ((tag === "h1" || tag === "h2" || tag === "h3" || tag === "p") && text.length >= 12) {
      if (rect.width < 180) {
        issues.push("narrow " + label + " (" + w + "x" + h + "): " + JSON.stringify(text.slice(0, 24)));
      }
      if (rect.width > 0 && rect.height / rect.width > 2.5 && text.length >= 15) {
        issues.push("tall-narrow " + label + " (" + w + "x" + h + "): " + JSON.stringify(text.slice(0, 24)));
      }
    }
  }

  if (measured === 0) {
    issues.push("no visible elements measured");
  }

  if (document.querySelector("[class*='closingBand-']")) {
    issues.push("unexpected closingBand element");
  }

  const footer = document.querySelector("footer.site-footer");
  if (!footer || isHidden(footer)) {
    issues.push("missing or hidden site-footer element");
  } else {
    const fr = footer.getBoundingClientRect();
    if (fr.height < 40) {
      issues.push("site-footer collapsed (" + Math.round(fr.width) + "x" + Math.round(fr.height) + ")");
    }
    if (mainEl && !isHidden(mainEl) && fr.top < mainEl.getBoundingClientRect().bottom - 1) {
      issues.push("site-footer overlaps main");
    }
  }

  return issues;
})()`;

const DOWNLOAD_STATE_EXPRESSION = `(() => {
  const root = document.querySelector("[class*='download-']");
  if (!root) return { status: "missing" };
  const note = (root.querySelector("[class*='note-']")?.textContent || "").trim();
  const version = (root.querySelector("[class*='version-']")?.textContent || "").trim();
  const main = root.querySelector("[class*='main-']");
  const mainTag = main ? main.tagName.toLowerCase() : "";
  const href = main && mainTag === "a" ? (main.getAttribute("href") || "") : "";

  const isPending =
    !note ||
    note === "最新版を確かめています" ||
    note === "Checking the latest release" ||
    note === "GitHub Releasesの最新版のページを開きます" ||
    note === "Opens the latest release on GitHub Releases";
  if (isPending) return { status: "loading", note };

  if (version === "v0.11.0") {
    if (mainTag === "a" && href.includes("/releases/download/v0.11.0/")) {
      return { status: "matched", note, version, href };
    }
    if (mainTag === "button") {
      return { status: "unsupported", note, version };
    }
  }

  if (
    note.includes("読み込めませんでした") ||
    note.includes("Could not load the list of files")
  ) {
    return { status: "failed", note };
  }

  return { status: "unexpected", note, version, mainTag, href };
})()`;

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitForDownloadState(cdp, sessionId, expectedKind, timeoutMs = 10_000) {
    const deadline = Date.now() + timeoutMs;
    let last = { status: "unknown" };
    while (Date.now() < deadline) {
        const { result, exceptionDetails } = await cdp.send(
            "Runtime.evaluate",
            { expression: DOWNLOAD_STATE_EXPRESSION, returnByValue: true },
            sessionId,
        );
        if (exceptionDetails) {
            return `download state eval error: ${exceptionDetails.text}`;
        }
        last = result.value ?? { status: "unknown" };
        if (last.status === expectedKind) return null;
        if (last.status !== "loading" && last.status !== "missing") {
            return `expected DownloadButton state "${expectedKind}", got ${JSON.stringify(last)}`;
        }
        await wait(50);
    }
    return `timed out waiting for DownloadButton state "${expectedKind}", last: ${JSON.stringify(last)}`;
}

async function main() {
    const browserPath = findBrowser();
    if (!browserPath) {
        console.error("No Chromium or Chrome binary found. Set CHROME_PATH to run layout checks.");
        process.exit(1);
    }

    const { server, port } = await startStaticServer();
    const baseUrl = `http://127.0.0.1:${port}${BASE}`;
    let cleanup = null;
    let cdp = null;
    const failures = [];
    let checks = 0;

    try {
        const browser = await launchBrowser(browserPath);
        cleanup = browser.cleanup;
        cdp = await CdpClient.connect(browser.wsUrl);

        for (const profile of PROFILES) {
            const { browserContextId } = await cdp.send("Target.createBrowserContext");
            const { targetId } = await cdp.send("Target.createTarget", {
                url: "about:blank",
                browserContextId,
            });
            const { sessionId } = await cdp.send("Target.attachToTarget", {
                targetId,
                flatten: true,
            });

            await cdp.send("Page.enable", {}, sessionId);
            await cdp.send("Network.enable", {}, sessionId);
            await cdp.send("Fetch.enable", { patterns: [{ urlPattern: "https://*" }] }, sessionId);
            await cdp.send("Emulation.setUserAgentOverride", { userAgent: profile.userAgent }, sessionId);

            const corsHeaders = [
                { name: "access-control-allow-origin", value: "*" },
                { name: "access-control-allow-methods", value: "GET, OPTIONS" },
                { name: "access-control-allow-headers", value: "accept" },
            ];

            const offFetch = cdp.on("Fetch.requestPaused", async (params, sid) => {
                if (sid !== sessionId) return;
                try {
                    if (profile.offline) {
                        await cdp.send(
                            "Fetch.failRequest",
                            { requestId: params.requestId, errorReason: "Failed" },
                            sessionId,
                        );
                    } else if (params.request?.method === "OPTIONS") {
                        await cdp.send(
                            "Fetch.fulfillRequest",
                            {
                                requestId: params.requestId,
                                responseCode: 204,
                                responseHeaders: corsHeaders,
                            },
                            sessionId,
                        );
                    } else {
                        await cdp.send(
                            "Fetch.fulfillRequest",
                            {
                                requestId: params.requestId,
                                responseCode: 200,
                                responseHeaders: [{ name: "content-type", value: "application/json" }, ...corsHeaders],
                                body: Buffer.from(FAKE_RELEASE).toString("base64"),
                            },
                            sessionId,
                        );
                    }
                } catch {
                    // Target may close while a late request is in flight.
                }
            });

            for (const locale of LOCALES) {
                const loaded = cdp.waitForEvent("Page.loadEventFired", sessionId);
                loaded.catch(() => {});
                await cdp.send(
                    "Emulation.setDeviceMetricsOverride",
                    { width: 1280, height: 900, deviceScaleFactor: 1, mobile: false },
                    sessionId,
                );
                await cdp.send("Page.navigate", { url: `${baseUrl}/${locale}/` }, sessionId);
                await loaded;
                const stateError = await waitForDownloadState(cdp, sessionId, profile.expectedReadyKind);
                if (stateError) {
                    failures.push(`[${profile.name}][${locale}] ${stateError}`);
                }

                for (const width of WIDTHS) {
                    await cdp.send(
                        "Emulation.setDeviceMetricsOverride",
                        { width, height: 900, deviceScaleFactor: 1, mobile: width < 640 },
                        sessionId,
                    );
                    const { result, exceptionDetails } = await cdp.send(
                        "Runtime.evaluate",
                        { expression: AUDIT_EXPRESSION, awaitPromise: true, returnByValue: true },
                        sessionId,
                    );
                    checks++;
                    if (exceptionDetails) {
                        failures.push(`[${profile.name}][${locale}][${width}px] eval error: ${exceptionDetails.text}`);
                    } else if (Array.isArray(result.value) && result.value.length > 0) {
                        for (const issue of result.value) {
                            failures.push(`[${profile.name}][${locale}][${width}px] ${issue}`);
                        }
                    }
                }
            }

            offFetch();
            await cdp.send("Target.disposeBrowserContext", { browserContextId });
        }
    } finally {
        cdp?.close();
        cleanup?.();
        server.close();
    }

    for (const failure of failures) console.error(failure);
    if (failures.length) process.exit(1);
    console.log(`layout ok (${checks} viewport checks across ${WIDTHS.join(", ")}px)`);
}

await main();
