import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";
import { localeAt, readLocale } from "../test/locales.ts";
import * as endpointPrivacy from "./endpointPrivacy.ts";

test("a lost network connection is told in the UI language, and only when it is known to be lost", async () => {
    const runtime = hooks(), shown: [unknown, unknown][] = [];
    const { networkConnection } = await loadModule<typeof import("./useHandleNetworkConnection.ts")>(new URL("./useHandleNetworkConnection.ts", import.meta.url), runtime, {
        "./endpointPrivacy": endpointPrivacy,
        "./useNotificationStatus.ts": { notices: { error: (message: unknown, options: unknown) => shown.push([message, options]) } },
        i18next: { t: (key: string) => `t:${key}` },
    });
    // The routes hand it the answer of /run/connected_network (domainReceivers.ts, #1326).
    const { handleNetworkConnection } = networkConnection;
    handleNetworkConnection(null);
    handleNetworkConnection(true);
    assert.deepEqual(shown, []);
    handleNetworkConnection(false);
    assert.deepEqual(shown, [["t:network_privacy.disconnected", { hide_duration: 8000 }]]);
    for (const language of ["en", "ja"]) {
        // A missing level fails here, as reading through it did.
        assert.equal(typeof localeAt(readLocale(language), "network_privacy.disconnected"), "string", language);
    }
});
