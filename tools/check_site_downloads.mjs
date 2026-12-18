// Checks how the guide's download button (site/theme/lib/releases.mjs) reads release
// assets: the files of v0.2.0 as published, the deb and rpm that 0.3.0 adds, layouts a later
// release may take, and files that are not downloads.
//
//   node tools/check_site_downloads.mjs          # the lists below
//   node tools/check_site_downloads.mjs --live   # also the latest release, from the GitHub API
//
// Exits 1 and names the release and the file when a rule reads one wrongly.
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const root = resolve(import.meta.dirname, "..");
const { classify, detectPlatform, formatSize, readRelease, recommend, LATEST_API, REPO_URL } = await import(
    pathToFileURL(resolve(root, "site/theme/lib/releases.mjs"))
);

const asset = (tag, name, size = 1) => ({
    name,
    size,
    browser_download_url: `${REPO_URL}/releases/download/${tag}/${encodeURIComponent(name)}`,
});
const release = (tag, names) => ({
    tag_name: tag,
    html_url: `${REPO_URL}/releases/tag/${tag}`,
    assets: names.map((name) => asset(tag, name)),
});
const withSums = (names) => names.flatMap((name) => [name, `${name}.sha256`]);

// What each release should list, as "os format variant arch" per file, and what the button
// offers on Windows and on Linux.
const CASES = [
    {
        title: "spaces around the CPU name",
        release: release("v1.0.0", ["ASTAROT Linux ARM64 release.AppImage"]),
        expect: { "ASTAROT Linux ARM64 release.AppImage": "linux appimage - arm64" },
        linux: null,
        linuxArm: "ASTAROT Linux ARM64 release.AppImage",
        skipped: 0,
    },
    {
        title: "v0.2.0 as published",
        release: release("v0.2.0", [
            "candidate-linux.json",
            "candidate-windows.json",
            "SHA256SUMS-linux",
            "SHA256SUMS-windows",
            ...withSums([
                "VRCT-VOX-0.2.0-linux-x64-vulkan-release.AppImage",
                "VRCT-VOX-0.2.0-linux-x64-vulkan-release.tar.gz",
                "VRCT-VOX.zip",
                "VRCT-VOX_cuda.zip",
                "VRCT-VOX_setup.exe",
            ]),
        ]),
        expect: {
            "VRCT-VOX_setup.exe": "windows installer - x64",
            "VRCT-VOX.zip": "windows zip cpu x64",
            "VRCT-VOX_cuda.zip": "windows zip cuda x64",
            "VRCT-VOX-0.2.0-linux-x64-vulkan-release.AppImage": "linux appimage vulkan x64",
            "VRCT-VOX-0.2.0-linux-x64-vulkan-release.tar.gz": "linux tar vulkan x64",
        },
        windows: "VRCT-VOX_setup.exe",
        linux: "VRCT-VOX-0.2.0-linux-x64-vulkan-release.AppImage",
        skipped: 0,
    },
    {
        title: "Windows ZIP files without an installer",
        release: release("v0.2.0", ["VRCT-VOX_cuda.zip", "VRCT-VOX.zip"]),
        expect: {
            "VRCT-VOX.zip": "windows zip cpu x64",
            "VRCT-VOX_cuda.zip": "windows zip cuda x64",
        },
        windows: "VRCT-VOX.zip",
        linux: null,
        skipped: 0,
    },
    {
        title: "0.3.0 with deb and rpm",
        release: release("v0.3.0", [
            "candidate-linux.json",
            "candidate-windows.json",
            "SHA256SUMS-linux",
            "SHA256SUMS-windows",
            ...withSums([
                "VRCT-VOX-0.3.0-linux-x64-vulkan-release.AppImage",
                "VRCT-VOX-0.3.0-linux-x64-vulkan-release.tar.gz",
                "VRCT-VOX-0.3.0-linux-x64-vulkan-release.deb",
                "VRCT-VOX-0.3.0-linux-x64-vulkan-release.rpm",
                "VRCT-VOX.zip",
                "VRCT-VOX_cuda.zip",
                "VRCT-VOX_setup.exe",
            ]),
        ]),
        expect: {
            "VRCT-VOX-0.3.0-linux-x64-vulkan-release.deb": "linux deb vulkan x64",
            "VRCT-VOX-0.3.0-linux-x64-vulkan-release.rpm": "linux rpm vulkan x64",
        },
        order: [
            "VRCT-VOX_setup.exe",
            "VRCT-VOX.zip",
            "VRCT-VOX_cuda.zip",
            "VRCT-VOX-0.3.0-linux-x64-vulkan-release.AppImage",
            "VRCT-VOX-0.3.0-linux-x64-vulkan-release.deb",
            "VRCT-VOX-0.3.0-linux-x64-vulkan-release.rpm",
            "VRCT-VOX-0.3.0-linux-x64-vulkan-release.tar.gz",
        ],
        windows: "VRCT-VOX_setup.exe",
        linux: "VRCT-VOX-0.3.0-linux-x64-vulkan-release.AppImage",
        skipped: 0,
    },
    {
        title: "a helper executable beside the Windows ZIP",
        release: release("v1.0.0", ["ASTAROT_helper.exe", "ASTAROT.zip"]),
        expect: { "ASTAROT_helper.exe": null, "ASTAROT.zip": "windows zip - x64" },
        windows: "ASTAROT.zip",
        skipped: 1,
    },
    {
        // One Windows build once CPU and CUDA are one (#288), and a CPU-only Linux build.
        title: "one Windows build, CPU Linux build",
        release: release(
            "v0.4.0",
            withSums([
                "VRCT-VOX.zip",
                "VRCT-VOX_setup.exe",
                "VRCT-VOX-0.4.0-linux-x64-cpu-release.AppImage",
                "VRCT-VOX-0.4.0-linux-x64-cpu-release.deb",
            ]),
        ),
        expect: {
            "VRCT-VOX.zip": "windows zip - x64",
            "VRCT-VOX-0.4.0-linux-x64-cpu-release.deb": "linux deb cpu x64",
        },
        windows: "VRCT-VOX_setup.exe",
        linux: "VRCT-VOX-0.4.0-linux-x64-cpu-release.AppImage",
        skipped: 0,
    },
    {
        title: "only the x64 AppImage has a CUDA alternative",
        release: release("v1.0.0", ["ASTAROT-x64.AppImage", "ASTAROT-x64-cuda.AppImage", "ASTAROT-arm64.AppImage"]),
        expect: {
            "ASTAROT-x64.AppImage": "linux appimage cpu x64",
            "ASTAROT-x64-cuda.AppImage": "linux appimage cuda x64",
            "ASTAROT-arm64.AppImage": "linux appimage - arm64",
        },
        linux: "ASTAROT-x64.AppImage",
        linuxArm: "ASTAROT-arm64.AppImage",
        skipped: 0,
    },
    {
        // Tauri's own bundle names, an arm64 build, a macOS disk image and files that are not
        // downloads at all.
        title: "Tauri bundle names and unknown files",
        release: release("v0.5.0", [
            "VRCT-VOX_0.5.0_x64-setup.exe",
            "VRCT-VOX_0.5.0_x64_en-US.msi",
            "VRCT-VOX_0.5.0_x64_en-US.msi.sig",
            "vrct-vox_0.5.0_amd64.deb",
            "vrct-vox_0.5.0_amd64.deb.asc",
            "vrct-vox_0.5.0_amd64.deb.minisig",
            "vrct-vox-0.5.0-1.x86_64.rpm",
            "VRCT-VOX_0.5.0_amd64.AppImage",
            "VRCT-VOX_0.5.0_aarch64.AppImage",
            "VRCT-VOX_0.5.0_aarch64.dmg",
            "latest.json",
            "VRCT-VOX-0.5.0-source.tar.gz",
            "VRCT-VOX-0.5.0.7z",
            "VRCT-VOX-0.5.0.flatpak",
        ]),
        expect: {
            "VRCT-VOX_0.5.0_x64-setup.exe": "windows installer - x64",
            "VRCT-VOX_0.5.0_x64_en-US.msi": "windows msi - x64",
            "vrct-vox_0.5.0_amd64.deb": "linux deb - x64",
            "vrct-vox_0.5.0_amd64.deb.asc": null,
            "vrct-vox_0.5.0_amd64.deb.minisig": null,
            "vrct-vox-0.5.0-1.x86_64.rpm": "linux rpm - x64",
            "VRCT-VOX_0.5.0_amd64.AppImage": "linux appimage - x64",
            "VRCT-VOX_0.5.0_aarch64.AppImage": "linux appimage - arm64",
            "VRCT-VOX_0.5.0_aarch64.dmg": "macos dmg - arm64",
            "VRCT-VOX-0.5.0-source.tar.gz": null,
            "VRCT-VOX-0.5.0.7z": null,
            "VRCT-VOX-0.5.0.flatpak": null,
            "latest.json": null,
        },
        windows: "VRCT-VOX_0.5.0_x64-setup.exe",
        windowsArm: null,
        linux: "VRCT-VOX_0.5.0_amd64.AppImage",
        linuxArm: "VRCT-VOX_0.5.0_aarch64.AppImage",
        macos: null,
        macosArm: "VRCT-VOX_0.5.0_aarch64.dmg",
        // The x64 files only; the source archive is not the Linux tar.gz.
        skipped: 3,
    },
    {
        title: "Linux AppImage for ARM64 only, deb and rpm for x64",
        release: release("v1.0.0", ["ASTAROT-arm64.AppImage", "ASTAROT-x64.deb", "ASTAROT-x64.rpm"]),
        expect: {
            "ASTAROT-arm64.AppImage": "linux appimage - arm64",
            "ASTAROT-x64.deb": "linux deb - x64",
            "ASTAROT-x64.rpm": "linux rpm - x64",
        },
        linux: "ASTAROT-x64.deb",
        linuxArm: "ASTAROT-arm64.AppImage",
        skipped: 0,
    },
    {
        // ADR-014, 2.10: the files are named ASTAROT from 0.7.0, and 0.7.x carries each one again
        // under its name up to 0.6.x for older links. A copy is not listed twice. Only Windows ZIP
        // packages carry individual .sha256 sidecars; all files are listed in SHA256SUMS-*.
        title: "0.7.0 named ASTAROT, with copies under the names up to 0.6.x",
        release: release("v0.7.0", [
            "candidate-linux.json",
            "candidate-windows.json",
            "SHA256SUMS-linux",
            "SHA256SUMS-windows",
            "latest.json",
            "ASTAROT-0.7.0-linux-x64-release.AppImage",
            "ASTAROT-0.7.0-linux-x64-release.tar.gz",
            "ASTAROT-0.7.0-linux-x64-release.deb",
            "ASTAROT-0.7.0-linux-x64-release.rpm",
            // The old ZIP name can appear before its ASTAROT counterpart.
            "VRCT-VOX.zip",
            "VRCT-VOX.zip.sha256",
            "ASTAROT.zip",
            "ASTAROT.zip.sha256",
            "ASTAROT_setup.exe",
            "VRCT-VOX-0.7.0-linux-x64-release.AppImage",
            "VRCT-VOX-0.7.0-linux-x64-release.tar.gz",
            "VRCT-VOX-0.7.0-linux-x64-release.deb",
            "VRCT-VOX-0.7.0-linux-x64-release.rpm",
            "VRCT-VOX_setup.exe",
        ]),
        expect: {
            "ASTAROT_setup.exe": "windows installer - x64",
            "ASTAROT.zip": "windows zip - x64",
            "ASTAROT-0.7.0-linux-x64-release.AppImage": "linux appimage - x64",
            "ASTAROT-0.7.0-linux-x64-release.deb": "linux deb - x64",
            "VRCT-VOX_setup.exe": null,
            "VRCT-VOX.zip": null,
            "VRCT-VOX-0.7.0-linux-x64-release.AppImage": null,
            "VRCT-VOX-0.7.0-linux-x64-release.deb": null,
        },
        order: [
            "ASTAROT_setup.exe",
            "ASTAROT.zip",
            "ASTAROT-0.7.0-linux-x64-release.AppImage",
            "ASTAROT-0.7.0-linux-x64-release.deb",
            "ASTAROT-0.7.0-linux-x64-release.rpm",
            "ASTAROT-0.7.0-linux-x64-release.tar.gz",
        ],
        windows: "ASTAROT_setup.exe",
        linux: "ASTAROT-0.7.0-linux-x64-release.AppImage",
        skipped: 0,
    },
    {
        title: "Linux archives for both CPUs, rpm for x64 only",
        release: release("v1.0.0", ["ASTAROT-linux-x64.tar.gz", "ASTAROT-linux-arm64.tar.gz", "ASTAROT-x64.rpm"]),
        expect: {
            "ASTAROT-linux-x64.tar.gz": "linux tar - x64",
            "ASTAROT-linux-arm64.tar.gz": "linux tar - arm64",
            "ASTAROT-x64.rpm": "linux rpm - x64",
        },
        linux: "ASTAROT-x64.rpm",
        linuxArm: "ASTAROT-linux-arm64.tar.gz",
        skipped: 0,
    },
    {
        // A file named VRCT-VOX without its ASTAROT counterpart is a file of its own.
        title: "a VRCT-VOX file alone is listed",
        release: release("v0.7.1", ["ASTAROT_setup.exe", "VRCT-VOX.zip", "VRCT-VOX.zip.sha256"]),
        expect: { "ASTAROT_setup.exe": "windows installer - x64", "VRCT-VOX.zip": "windows zip - x64" },
        windows: "ASTAROT_setup.exe",
        windowsArm: null,
        skipped: 0,
    },
    {
        title: "Windows installers for both CPUs",
        release: release("v1.0.0", ["ASTAROT-x64-setup.exe", "ASTAROT-arm64-setup.exe"]),
        expect: {
            "ASTAROT-x64-setup.exe": "windows installer - x64",
            "ASTAROT-arm64-setup.exe": "windows installer - arm64",
        },
        windows: "ASTAROT-x64-setup.exe",
        windowsArm: "ASTAROT-arm64-setup.exe",
        skipped: 0,
    },
    {
        title: "Windows MSI and ZIP without a setup executable",
        release: release("v0.5.0", ["VRCT-VOX.zip", "VRCT-VOX_0.5.0_x64_en-US.msi"]),
        expect: {
            "VRCT-VOX.zip": "windows zip - x64",
            "VRCT-VOX_0.5.0_x64_en-US.msi": "windows msi - x64",
        },
        windows: "VRCT-VOX_0.5.0_x64_en-US.msi",
        skipped: 0,
    },
    {
        // From 0.8.0: no VRCT-VOX legacy copies, and only ASTAROT.zip carries a .sha256 sidecar.
        title: "0.8.0 with ASTAROT files and SHA256SUMS only (except Windows ZIP sidecar)",
        release: release("v0.8.0", [
            "candidate-linux.json",
            "candidate-windows.json",
            "SHA256SUMS-linux",
            "SHA256SUMS-windows",
            "latest.json",
            "ASTAROT-0.8.0-linux-x64-release.AppImage",
            "ASTAROT-0.8.0-linux-x64-release.tar.gz",
            "ASTAROT-0.8.0-linux-x64-release.deb",
            "ASTAROT-0.8.0-linux-x64-release.rpm",
            "ASTAROT.zip",
            "ASTAROT.zip.sha256",
            "ASTAROT_setup.exe",
        ]),
        expect: {
            "ASTAROT_setup.exe": "windows installer - x64",
            "ASTAROT.zip": "windows zip - x64",
            "ASTAROT-0.8.0-linux-x64-release.AppImage": "linux appimage - x64",
            "ASTAROT-0.8.0-linux-x64-release.deb": "linux deb - x64",
            "ASTAROT-0.8.0-linux-x64-release.rpm": "linux rpm - x64",
            "ASTAROT-0.8.0-linux-x64-release.tar.gz": "linux tar - x64",
        },
        windows: "ASTAROT_setup.exe",
        windowsArm: null,
        linux: "ASTAROT-0.8.0-linux-x64-release.AppImage",
        linuxArm: null,
        skipped: 0,
    },
    {
        title: "a tar archive without an OS name",
        release: release("v1.0.0", ["ASTAROT-1.0.0.tar.gz"]),
        expect: { "ASTAROT-1.0.0.tar.gz": null },
        windows: null,
        linux: null,
        skipped: 1,
    },
    {
        title: "compressed Linux tar archives",
        release: release("v1.0.0", ["ASTAROT-linux-x64.tgz", "ASTAROT-linux-x64.tar.xz", "ASTAROT-linux-x64.tar.zst"]),
        expect: {
            "ASTAROT-linux-x64.tgz": "linux tar - x64",
            "ASTAROT-linux-x64.tar.xz": "linux tar - x64",
            "ASTAROT-linux-x64.tar.zst": "linux tar - x64",
        },
        skipped: 0,
    },
    {
        title: "only a Darwin ZIP",
        release: release("v1.0.0", ["ASTAROT-darwin-x64.zip"]),
        expect: { "ASTAROT-darwin-x64.zip": "macos zip - x64" },
        windows: null,
        linux: null,
        macos: "ASTAROT-darwin-x64.zip",
        skipped: 0,
    },
    {
        title: "only source archives",
        release: release("v1.0.0", ["ASTAROT-source.zip", "ASTAROT-linux-src.tar.gz"]),
        expect: { "ASTAROT-source.zip": null, "ASTAROT-linux-src.tar.gz": null },
        windows: null,
        linux: null,
        skipped: 2,
    },
    {
        title: "a ZIP marked for Linux",
        release: release("v1.0.0", ["ASTAROT-linux-x64.zip"]),
        expect: { "ASTAROT-linux-x64.zip": "linux zip - x64" },
        windows: null,
        skipped: 0,
    },
    {
        title: "a valid download after incomplete release assets",
        release: {
            ...release("v1.0.0", []),
            assets: [null, { name: "missing-url.zip" }, asset("v1.0.0", "ASTAROT.zip")],
        },
        expect: { "missing-url.zip": null, "ASTAROT.zip": "windows zip - x64" },
        windows: "ASTAROT.zip",
        skipped: 1,
    },
    {
        title: "a release without files",
        release: release("v9.9.9", []),
        expect: {},
        windows: null,
        linux: null,
        skipped: 0,
    },
];

const failures = [];
const fail = (title, message) => failures.push(`${title}: ${message}`);
const describe = (item) => (item ? [item.os, item.format, item.variant ?? "-", item.arch ?? "-"].join(" ") : null);

for (const test of CASES) {
    const read = readRelease(test.release);
    const byName = new Map(read.downloads.map((item) => [item.name, item]));
    for (const [name, want] of Object.entries(test.expect)) {
        const got = describe(byName.get(name));
        if (got !== want) fail(test.title, `${name} reads as ${got ?? "not listed"}, expected ${want ?? "not listed"}`);
    }
    for (const item of read.downloads) {
        const source = test.release.assets.find((asset) => asset?.name === item.name);
        if (item.url !== source?.browser_download_url)
            fail(test.title, `${item.name} links to ${item.url}, expected ${source?.browser_download_url}`);
    }
    if (test.order) {
        const got = read.downloads.map((item) => item.name);
        if (got.join("\n") !== test.order.join("\n")) fail(test.title, `order is\n  ${got.join("\n  ")}`);
    }
    const menu = read.groups.flatMap((group) => group.items.map((item) => `${group.os} ${item.name}`));
    const expected = read.downloads.map((item) => `${item.os} ${item.name}`);
    if (menu.join("\n") !== expected.join("\n")) fail(test.title, `download menu lists\n  ${menu.join("\n  ")}`);
    for (const [os, arch, key] of [
        ["windows", "x64", "windows"],
        ["windows", "arm64", "windowsArm"],
        ["linux", "x64", "linux"],
        ["linux", "arm64", "linuxArm"],
        ["macos", "x64", "macos"],
        ["macos", "arm64", "macosArm"],
    ]) {
        if (!(key in test)) continue;
        const got = recommend(read.downloads, os, arch)?.name ?? null;
        if (got !== test[key]) fail(test.title, `${os} ${arch} is offered ${got}, expected ${test[key]}`);
    }
    if (recommend(read.downloads, "macos") && !read.downloads.some((item) => item.os === "macos"))
        fail(test.title, "macOS is offered a file");
    if (read.skipped !== test.skipped) fail(test.title, `${read.skipped} files left out, expected ${test.skipped}`);
    if (read.page !== test.release.html_url)
        fail(test.title, `release page is ${read.page}, expected ${test.release.html_url}`);
    if (read.tag !== test.release.tag_name) fail(test.title, `version reads as ${read.tag}`);
}

for (const [bytes, expected] of [
    [0, ""],
    [1023, "1023 B"],
    [1024, "1.0 KB"],
    [3_092_225, "2.9 MB"],
    [100 * 1024 ** 2, "100 MB"],
    [1024 ** 3, "1.0 GB"],
]) {
    const item = classify(asset("v0.8.0", "ASTAROT.zip", bytes));
    const label = item && formatSize(item.size);
    if (label !== expected) fail("ASTAROT.zip", `${bytes} bytes displayed as "${label}", expected "${expected}"`);
}

// Files outside this repository's releases never become links.
if (classify({ name: "VRCT-VOX_setup.exe", browser_download_url: "https://example.com/VRCT-VOX_setup.exe" })) {
    failures.push("a file outside the repository's releases is listed");
}
if (classify({ name: "ASTAROT.zip", browser_download_url: `${REPO_URL}/releases/tag/v0.8.0` })) {
    failures.push("a release page is listed as a ZIP download");
}
if (readRelease({ html_url: "https://example.com/releases/tag/v1" }).page !== `${REPO_URL}/releases`) {
    failures.push("an external release page did not fall back to the repository's releases");
}
for (const path of ["releases-old/tag/v1", "releases/../issues"]) {
    if (readRelease({ html_url: `${REPO_URL}/${path}` }).page !== `${REPO_URL}/releases`)
        failures.push(`${path} did not fall back to the repository's releases`);
}
if (readRelease(null).downloads.length !== 0 || readRelease({ assets: "x" }).downloads.length !== 0) {
    failures.push("a broken API answer is not read as an empty release");
}

const PLATFORMS = [
    [{ userAgent: "Mozilla/5.0 (Windows NT 10.0; ARM64)" }, "windows arm64"],
    [{ userAgent: "Mozilla/5.0", platform: "Win32" }, "windows x64"],
    [
        { userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0 Safari/537.36" },
        "windows x64",
    ],
    [{ userAgent: "Mozilla/5.0 (X11; FreeBSD amd64; rv:133.0) Gecko/20100101 Firefox/133.0" }, "other x64"],
    [{ userAgent: "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0" }, "linux x64"],
    [{ userAgent: "Mozilla/5.0 (X11; Linux aarch64) AppleWebKit/537.36 Chrome/131.0 Safari/537.36" }, "linux arm64"],
    [
        {
            userAgent:
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/18.1 Safari/605.1.15",
        },
        "macos x64",
    ],
    [{ userAgent: "Mozilla/5.0", platform: "MacIntel" }, "macos x64"],
    [
        { userAgent: "Mozilla/5.0 (X11; Linux x86_64)", userAgentData: { platform: "Android", mobile: false } },
        "other x64",
    ],
    [
        { userAgent: "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Chrome/131.0 Mobile Safari/537.36" },
        "other x64",
    ],
    [{ userAgent: "Mozilla/5.0 (iPad; CPU OS 18_1 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148" }, "other x64"],
    [
        { userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148" },
        "other x64",
    ],
    [
        { userAgent: "Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 Chrome/131.0 Safari/537.36" },
        "other x64",
    ],
    [{ userAgent: "Mozilla/5.0" }, "other x64"],
    [{ userAgent: "Mozilla/5.0", userAgentData: { platform: "Windows", mobile: false } }, "windows x64"],
    [{ userAgent: "Mozilla/5.0", userAgentData: { platform: "Windows", mobile: true } }, "other x64"],
    [{ userAgent: "Mozilla/5.0 (X11; Linux)", platform: "Linux aarch64" }, "linux arm64"],
];
for (const [nav, want] of PLATFORMS) {
    const { os, arch } = detectPlatform(nav);
    if (`${os} ${arch}` !== want) failures.push(`${nav.userAgent} reads as ${os} ${arch}, expected ${want}`);
}

if (process.argv.includes("--live")) {
    const response = await fetch(LATEST_API, { headers: { Accept: "application/vnd.github+json" } });
    if (!response.ok) {
        failures.push(`latest release: the API answered ${response.status}`);
    } else {
        const read = readRelease(await response.json());
        console.log(`latest release ${read.tag}:`);
        for (const item of read.downloads) console.log(`  ${describe(item).padEnd(30)} ${item.name}`);
        console.log(`  left out: ${read.skipped}`);
        for (const os of ["windows", "linux"]) {
            const offered = recommend(read.downloads, os);
            console.log(`  ${os} button: ${offered?.name ?? "none"}`);
            if (!offered) failures.push(`latest release ${read.tag}: nothing to offer on ${os}`);
        }
    }
}

if (failures.length) {
    console.error(failures.join("\n"));
    process.exit(1);
}
console.log(`download rules: ${CASES.length} releases, ${PLATFORMS.length} browsers read as expected`);
