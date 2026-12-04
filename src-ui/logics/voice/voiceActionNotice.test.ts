import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";

// The top bar's stop and the route's mute and resume are pressed away from the settings page that
// shows the voice's error, so a refusal of one is said where the user is, naming the page to check
// (#1328: the refused request says it, voiceActionNotice.ts).
const load = async (exists: (key: string) => boolean = () => false, sessionRegistry: { backend_subprocess: unknown } = { backend_subprocess: { pid: 1 } }) => {
    const notices: [string, unknown][] = [];
    const module = await loadModule<typeof import("./voiceActionNotice.ts")>(new URL("./voiceActionNotice.ts", import.meta.url), hooks(), {
        i18next: { t: (key: string, values?: object) => values ? `${key} ${JSON.stringify(values)}` : key, exists },
        "@store": { sessionRegistry },
        "../common/useNotificationStatus.ts": { notices: { error: (message: string, options: unknown) => { notices.push([message, options]); } } },
    });
    return { say: module.sayRefusedVoiceAction, notices };
};

test("a refused stop, mute or resume is said with its page to check, or in its code's own words", async () => {
    const s = await load();
    s.say("/run/stop_voice", "voice_route_closed");
    s.say("/run/mute_voice", "voice_request_failed");
    assert.deepEqual(s.notices, [
        [`voice_route_closed · voice_ui.check_settings ${JSON.stringify({ page: "main_page.tts" })}`, { category_id: "voice_action:/run/stop_voice" }],
        [`voice_request_failed · voice_ui.check_settings ${JSON.stringify({ page: "voice_ui.mute_row" })}`, { category_id: "voice_action:/run/mute_voice" }],
    ]);
    const own = await load(key => key === "voice_ui.errors.voice_route_closed");
    own.say("/run/resume_voice", "voice_route_closed");
    assert.deepEqual(own.notices, [["voice_ui.errors.voice_route_closed", { category_id: "voice_action:/run/resume_voice" }]]);
});

test("a stop the stopped engine could not take is not told again, but one the engine refused is", async () => {
    const stopped = await load(undefined, { backend_subprocess: null });
    stopped.say("/run/stop_voice", "backend_unavailable");
    assert.deepEqual(stopped.notices, []);
    const running = await load();
    running.say("/run/stop_voice", "backend_unavailable");
    assert.equal(running.notices.length, 1);
});
