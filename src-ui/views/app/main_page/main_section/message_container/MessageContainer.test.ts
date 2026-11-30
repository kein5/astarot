import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, findIn } from "../../../../../logics/test/hookHarness.ts";

// #912: the composer starts at the ratio already known (the saved one, or the store's default),
// so the log above does not jump once the first frame is drawn.
test("the composer's first frame is drawn at the ratio already known", async () => {
    const runtime = hooks();
    const { MessageContainer } = await loadModule<typeof import("./MessageContainer.tsx")>(new URL("./MessageContainer.tsx", import.meta.url), runtime, {
        "react-resizable-layout": { useResizable: () => ({ position: 0, separatorProps: {} }) },
        "./log_box/LogBox": { LogBox: "log" },
        "./message_log_settings_container/MessageLogSettingsContainer": { MessageLogSettingsContainer: "log-settings" },
        "./message_input_box/MessageInputBox": { MessageInputBox: "composer" },
        "./message_input_box/ChatboxLengthWarning": { ChatboxLengthWarning: "warning" },
        "@logics_main": { useMessageInputBoxRatio: () => ({ currentMessageInputBoxRatio: { data: 35 }, asyncSetMessageInputBoxRatio: () => {} }) },
        "@logics_common": { MessageActionsProvider: "provider" },
        "../../../others/vrchat_presence/VrchatLogLine": { VrchatLogLine: "vrchat-line" },
    });
    const tree = runtime.render(MessageContainer.type, {});
    const composer = findIn(tree, node => node.props?.className === "message_box_resize_wrapper");
    assert.equal(composer.props.style.height, "35%");
    // #1515: the step that turns OSC on in VRChat stands above the log, not in it, so it does not
    // scroll away with the rows.
    const column = findIn(tree, node => node.props?.className === "container");
    const parts = [column.props.children].flat().filter(Boolean).map(node => typeof node.type === "string" ? node.type : node.props?.className);
    assert.deepEqual(parts.slice(0, 2), ["vrchat-line", "div"]);
    assert.equal(findIn(tree, node => node.type === "vrchat-line").props.className, "vrchat_line");
    runtime.unmount();
});
