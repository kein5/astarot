import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../test/hookHarness.ts";

// The module on a React whose useContext answers what the test holds: the provider's value, or
// null for a view drawn outside it. The contexts read are kept, in order.
async function setup() {
    const runtime = hooks(), read: unknown[] = [];
    let value: unknown = null;
    const message = { sendMessage: () => {}, updateMessageInputValue: () => {}, startTyping: () => {}, stopTyping: () => {} };
    const module = await loadModule<typeof import("./MessageActions.tsx")>(new URL("./MessageActions.tsx", import.meta.url), runtime, {
        react: { ...runtime.api, useContext: (context: unknown) => { read.push(context); return value; } },
        "./useMessage": { useMessage: () => message },
    });
    const provided = runtime.render(module.MessageActionsProvider, { children: null });
    return { runtime, module, read, provided, give: (next: unknown) => { value = next; } };
}

test("a view inside the provider gets its actions, from the provider's own context", async () => {
    const { runtime, module, read, provided, give } = await setup();
    const actions: unknown = provided.props.value;
    give(actions);
    assert.equal(runtime.render(module.useProvidedMessageActions), actions);
    assert.equal(runtime.render(module.useMessageActions), actions);
    assert.deepEqual(read, [provided.type, provided.type], "both read the context the provider gives");
});

test("outside the provider, the log reads no actions and a view that needs them stops", async () => {
    const { runtime, module, give } = await setup();
    give(null);
    assert.equal(runtime.render(module.useMessageActions), null);
    assert.throws(() => runtime.render(module.useProvidedMessageActions), { name: "TypeError", message: /outside MessageActionsProvider/ });
});
