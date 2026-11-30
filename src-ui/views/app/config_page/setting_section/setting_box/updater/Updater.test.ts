import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, nodesIn, kitStandIns, draw } from "../../../../../../logics/test/hookHarness.ts";
import * as appUpdateLogic from "../../../../../../logics/common/appUpdate.ts";
import type { AppUpdateState } from "../../../../../../logics/common/appUpdate.ts";

// #614: the update page shows its general words as hints. How a copy that updates here is updated
// is the heading's hint; why a copy cannot update here, and whom the app asks at each start, stay
// on screen.
// What a test changes from the stand-ins: the rest of the update's state, what an install answers
// (an update_* code when it could not be applied), and the update channel of the settings.
interface PageOptions {
    state?: Partial<AppUpdateState>;
    installCode?: string | null;
    channel?: unknown;
}
async function page(info: AppUpdateState["info"], status: AppUpdateState["status"] = appUpdateLogic.INITIAL_APP_UPDATE.status,
    { state = {}, installCode = null, channel = "stable" }: PageOptions = {}) {
    const runtime = hooks(), calls: unknown[] = [], notices: unknown[] = [];
    const appUpdate: AppUpdateState = { ...appUpdateLogic.INITIAL_APP_UPDATE, info, status, version: "0.6.1", ...state };
    const { Updater } = await loadModule<typeof import("./Updater.tsx")>(new URL("./Updater.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key}:${JSON.stringify(values)}` : key }) },
        "@logics_common": { useSoftwareVersion: () => ({ currentSoftwareVersion: { data: "0.6.0" } }),
            useNotificationStatus: () => ({ showNotification_Error: (...args: unknown[]) => notices.push(args) }) },
        "@logics_configs": { useOthers: () => ({ currentEnableCheckSoftwareUpdates: { state: "ok", data: true }, toggleEnableCheckSoftwareUpdates() {},
            currentReleaseChannel: { state: "ok", data: channel }, setReleaseChannel: (value: string) => calls.push(["channel", value]) }) },
        "../../../../../../logics/common/useAppUpdate": { useAppUpdate: () => ({ appUpdate, loadAppUpdateInfo: () => calls.push(["load info"]),
            checkAppUpdate: (options: unknown) => calls.push(["check", options]),
            installAppUpdate: async () => { calls.push(["install"]); return installCode; } }) },
        "../../../../../../logics/common/appUpdate.ts": appUpdateLogic,
        "../_components": { SectionLabelComponent: "heading" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/_atoms/_open_webpage_button/_OpenWebpageButton": { _OpenWebpageButton: "link" },
        "../_templates/Templates": { SwitchContainer: "switch", DropdownMenuContainer: "dropdown" },
    });
    const tree = runtime.render(Updater);
    const one = (type: string) => nodesIn(tree).filter(node => node.type === type);
    const readout = one("readout")[0];
    return { tree, calls, notices, buttons: nodesIn(tree).filter(node => node.type === kitStandIns.Button),
        heading: one("heading")[0], policies: one("p").filter(node => node.props.className === "policy"), toggle: one("switch")[0],
        readout, lines: nodesIn(readout).filter(node => node.type === "p"), link: one("link")[0],
        channel: nodesIn(tree).find(node => typeof node.type === "function" && node.type.name === "ReleaseChannelItem") };
}
const info = (kind: string, mode: "install" | "manual" | "package_manager" | "disabled") =>
    ({ kind, mode, channel: "stable", current_version: "0.6.0", package_manager: null });

test("a copy that updates here says how in its heading's hint, with no paragraph before its buttons", async () => {
    const { tree, heading, policies } = await page(info("windows_installer", "install"));
    assert.equal(tree.type, "hints", "the page is inside HintDescriptions");
    assert.equal(heading.props.desc, "app_update.policy.install");
    assert.deepEqual(policies, []);
});

test("why a copy cannot update here stays on screen", async () => {
    for (const [kind, mode, policy] of [["windows_portable", "manual", "windows_portable"], ["linux_archive", "manual", "linux_archive"],
        ["appimage_read_only", "manual", "appimage_read_only"], ["deb", "package_manager", "package_manager"]] as const) {
        const { heading, policies } = await page(info(kind, mode));
        assert.equal(heading.props.desc, undefined, kind);
        assert.deepEqual(policies.map(node => node.props.children), [`app_update.policy.${policy}`], kind);
    }
});

test("that the app asks at each start stays on screen beside its switch; whom it asks is the hint", async () => {
    const { toggle } = await page(info("windows_installer", "install"));
    assert.deepEqual([toggle.props.label, toggle.props.lead, toggle.props.desc, toggle.props.keep_desc],
        ["app_update.check_at_start", "app_update.check_at_start_lead", "app_update.check_at_start_desc", undefined]);
    // A copy that never checks has no such setting.
    assert.equal((await page(info("deb", "package_manager"))).toggle, undefined);
});

// Install is the kit's primary Button and Check its quiet one, the outline beside the filled one.
// Both wait while a check or an installation runs.
test("install and check are the kit's primary and quiet buttons, and wait while one runs", async () => {
    const offered = await page(info("windows_installer", "install"), "available");
    assert.deepEqual(offered.buttons.map(button => [button.props.tone, button.props.disabled, button.props.children]),
        [["primary", false, 'app_update.install:{"version":"0.6.1"}'], ["quiet", false, "app_update.check"]]);
    await offered.buttons[0].props.onClick();
    offered.buttons[1].props.onClick();
    assert.deepEqual(offered.calls, [["load info"], ["install"], ["check", { channel: "stable" }]]);
    assert.deepEqual(offered.notices, [], "an install that goes on says nothing more");
    // A copy that only checks has no install; while a check runs, Check waits.
    const checking = await page(info("windows_portable", "manual"), "checking");
    assert.deepEqual(checking.buttons.map(button => [button.props.tone, button.props.disabled]), [["quiet", true]]);
    // A copy that never checks has neither.
    assert.deepEqual((await page(info("deb", "package_manager"))).buttons, []);
});

test("before this copy's install kind is known, the page shows the running version and offers nothing", async () => {
    const { calls, readout, lines, policies, buttons, toggle, heading, link } = await page(null);
    assert.deepEqual(calls, [["load info"]], "the page asks for it when it is drawn");
    assert.equal(readout.props.tone, "neutral");
    assert.deepEqual(lines.map(node => node.props.children), [["ASTAROT ", "0.6.0", false]]);
    assert.equal(heading.props.desc, undefined);
    assert.deepEqual([policies, buttons, toggle], [[], [], undefined]);
    assert.deepEqual([link.props.webpage_url, link.props.open_webpage_label], ["https://github.com/kein5/astarot/releases", "fork_distribution.releases"]);
});

test("a development build says it does not use in-app updates, with no check and no switch", async () => {
    const { policies, buttons, toggle } = await page(info("development", "disabled"));
    assert.deepEqual(policies.map(node => node.props.children), ["app_update.policy.disabled"]);
    assert.deepEqual([buttons, toggle], [[], undefined]);
});

// The readout says where the update is, in the tone of what it means: busy while it works, active
// while an update is offered, failed when it went wrong.
test("the readout says each step of a check and an install", async () => {
    const installer = info("windows_installer", "install");
    const cases: [AppUpdateState["status"], PageOptions["state"], string[], string, string | undefined][] = [
        ["idle", {}, [], "neutral", undefined],
        ["checking", {}, ["app_update.status.checking"], "neutral", "working"],
        ["up_to_date", {}, ["app_update.status.up_to_date"], "neutral", undefined],
        ["available", {}, ['app_update.status.available:{"version":"0.6.1"}'], "active", undefined],
        ["downloading", {}, ["app_update.status.downloading"], "active", "working"],
        ["downloading", { progress: { downloaded: 50, total: 200 } }, ['app_update.status.downloading_percent:{"percent":25}'], "active", "working"],
        ["installing", {}, ["app_update.status.installing"], "active", "working"],
        ["error", { error: "update_check_failed" }, ["app_update.errors.update_check_failed"], "failed", undefined],
    ];
    for (const [status, state, said, tone, progress] of cases) {
        const { readout, lines } = await page(installer, status, { state });
        assert.deepEqual(lines.slice(1).map(node => node.props.children), said, status);
        assert.deepEqual([readout.props.tone, readout.props.progress], [tone, progress], status);
    }
});

test("an install that could not be applied says why in a notice too", async () => {
    const { buttons, calls, notices } = await page(info("windows_installer", "install"), "available", { installCode: "update_download_failed" });
    await buttons[0].props.onClick();
    assert.deepEqual(calls, [["load info"], ["install"]]);
    assert.deepEqual(notices, [["app_update.errors.update_download_failed", { category_id: "app_update" }]]);
});

test("a beta build says so beside its version", async () => {
    const beta = await page({ ...info("appimage", "install"), channel: "beta", current_version: "0.7.0-beta.4" });
    const [version] = beta.lines;
    assert.equal(version.props.children[1], "0.7.0-beta.4", "the version this copy reports, not the settings' copy of it");
    const mark = nodesIn(version).find(node => node.type === "span");
    assert.equal(mark?.props.children.join(""), " app_update.beta_channel");
    const stable = await page(info("appimage", "install"));
    assert.equal(nodesIn(stable.lines[0]).some(node => node.type === "span"), false);
});

test("an update found links to its own release notes", async () => {
    const url = "https://github.com/kein5/astarot/releases/tag/v0.6.1";
    const { link } = await page(info("windows_portable", "manual"), "available", { state: { release_url: url } });
    assert.deepEqual([link.props.webpage_url, link.props.open_webpage_label], [url, 'app_update.release_page:{"version":"0.6.1"}']);
});

// #466, #1537: which releases the in-app update offers is chosen here, with the other update
// settings, by a copy that checks here. Stable by default; Beta gets the betas too.
test("the update channel is chosen beside the update settings: Stable by default, or Beta", async () => {
    const dropdownOf = async (channel: unknown) => {
        const { channel: item, calls } = await page(info("windows_installer", "install"), undefined, { channel });
        assert.ok(item);
        return { dropdown: draw(item), calls };
    };
    const { dropdown, calls } = await dropdownOf("stable");
    assert.equal(dropdown.type, "dropdown");
    assert.deepEqual([dropdown.props.setting_id, dropdown.props.label, dropdown.props.desc],
        ["release_channel", "config_page.updater.release_channel.label", "config_page.updater.release_channel.desc"]);
    assert.deepEqual(dropdown.props.list, { stable: "config_page.updater.release_channel.stable", beta: "config_page.updater.release_channel.beta" });
    assert.equal(dropdown.props.selected_id, "stable");
    // Not known yet, or anything else: Stable, the default.
    assert.equal((await dropdownOf(null)).dropdown.props.selected_id, "stable");
    assert.equal((await dropdownOf("beta")).dropdown.props.selected_id, "beta");
    dropdown.props.selectFunction({ selected_id: "beta" });
    assert.deepEqual(calls, [["load info"], ["channel", "beta"]]);
    // A copy that checks only (the ZIP) chooses too; one updated by its package manager never checks.
    assert.ok((await page(info("windows_portable", "manual"))).channel);
    assert.equal((await page(info("deb", "package_manager"))).channel, undefined);
});
