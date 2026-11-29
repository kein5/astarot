import { FEATURE_SWITCH_IDS } from "../../catalog/index.ts";
import { SWITCH_BLOCK_ACTIONS, SWITCH_BLOCK_REASONS } from "../../main/switchBlocks.ts";
import type { FeatureReadiness } from "../../main/switchBlocks.ts";
import { codec, isRecord, listOf, object } from "./decode.ts";
import type { Check } from "./decode.ts";

// One of a fixed list of words.
const oneOf = (words: readonly string[], what: string): Check => (value, at) =>
    typeof value === "string" && words.includes(value) ? null : `${at} is not ${what}`;
const reason = oneOf(SWITCH_BLOCK_REASONS, "a reason a switch is held off for");
const action = oneOf(SWITCH_BLOCK_ACTIONS, "a place that provides what a switch needs");

// One switch: ready, or held off with its reason, where it is provided (null: nothing to do but
// wait) and, when more than one thing is missing, all of them.
const switchReadiness: Check = (value, at) => {
    if (!isRecord(value)) return `${at} is not an object`;
    if (value.ready === true) return null;
    if (value.ready !== false) return `${at}.ready is not true or false`;
    return reason(value.reason, `${at}.reason`)
        ?? (value.action === null ? null : action(value.action, `${at}.action`))
        ?? (value.missing === undefined ? null : listOf(reason)(value.missing, `${at}.missing`));
};

// /get/data/feature_readiness (native/core/src/controller/readiness.rs), answered and sent again
// when it changes: every main switch, ready or held off.
export const featureReadiness = codec<FeatureReadiness>(object(Object.fromEntries(FEATURE_SWITCH_IDS.map(id => [id, switchReadiness]))));
