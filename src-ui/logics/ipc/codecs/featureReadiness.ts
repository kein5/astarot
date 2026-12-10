import { FEATURE_SWITCH_IDS } from "../../catalog/index.ts";
import { BUDGET_RESOURCES, SWITCH_BLOCK_ACTIONS, SWITCH_BLOCK_REASONS } from "../../main/switchBlocks.ts";
import type { FeatureReadiness } from "../../main/switchBlocks.ts";
import { codec, isRecord, listOf, object, oneOf } from "./decode.ts";
import type { Check } from "./decode.ts";

const reason = oneOf(SWITCH_BLOCK_REASONS, "a reason a switch is held off for");
const action = oneOf(SWITCH_BLOCK_ACTIONS, "a place that provides what a switch needs");
const bytes: Check = (value, at) => Number.isSafeInteger(value) && (value as number) >= 0 ? null : `${at} is not a number of bytes`;

// Safe mode's hold (#1971): the memory, the predicted total and the line, in bytes.
const budget = object({ resource: oneOf(BUDGET_RESOURCES, "a memory safe mode watches"), predicted_bytes: bytes, limit_bytes: bytes });

// One switch: ready, or held off with its reason, where it is provided (null: nothing to do but
// wait), when more than one thing is missing all of them, and when safe mode holds it the memory.
const switchReadiness: Check = (value, at) => {
    if (!isRecord(value)) return `${at} is not an object`;
    if (value.ready === true) return null;
    if (value.ready !== false) return `${at}.ready is not true or false`;
    return reason(value.reason, `${at}.reason`)
        ?? (value.action === null ? null : action(value.action, `${at}.action`))
        ?? (value.missing === undefined ? null : listOf(reason)(value.missing, `${at}.missing`))
        ?? (value.budget === undefined ? null : budget(value.budget, `${at}.budget`));
};

// /get/data/feature_readiness (native/core/src/controller/readiness.rs), answered and sent again
// when it changes: every main switch, ready or held off.
export const featureReadiness = codec<FeatureReadiness>(object(Object.fromEntries(FEATURE_SWITCH_IDS.map(id => [id, switchReadiness]))));
