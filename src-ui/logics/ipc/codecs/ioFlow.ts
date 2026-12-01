import { GRAPH_OUTPUTS } from "../../flow/flowGraph.ts";
import type { IoFlow } from "../../flow/ioFlow.ts";
import { anything, boolean, codec, listOf, nullable, object, optional, string } from "./decode.ts";
import type { Check } from "./decode.ts";

// One lane of /get/data/io_flow (describe in native/core/src/controller/voice/flow.rs): the
// user's voice or typed chat, its translation and its outputs, each on or off. The panel lists the
// targets and draws each output by its id; their other fields it reads with fallbacks.
const lane = object({
    on: boolean,
    recognition: optional(object({})),
    translation: object({ on: boolean, targets: listOf(anything) }),
    outputs: listOf(object({ id: string, on: boolean })),
});
type Lanes = { readonly [input in "voice" | "chat"]: { readonly outputs: readonly { readonly id: string }[] } };
const lanes = object({ voice: lane, chat: lane });

// The core's voice lane lists every output. The panel draws each output from its row in a lane,
// so a map where an output has no row, but the live voice, which stands in for its own, is not one
// the panel can draw (FlowGraph.tsx).
export const ioFlowShape: Check = (value, at) => {
    const map = codec<Lanes>(lanes, at).decode(value);
    if (!map.ok) return map.error;
    const ids = new Set([...map.value.voice.outputs, ...map.value.chat.outputs].map(row => row.id));
    const missing = GRAPH_OUTPUTS.find(id => id !== "live_voice" && !ids.has(id));
    return missing === undefined ? null : `${at} has no row for the output ${missing}`;
};

// /get/data/io_flow, polled while the flow panel is open: the route map, or null while the core
// has no voice to describe.
export const ioFlow = codec<IoFlow | null>(nullable(ioFlowShape));
