// What turning each main switch on is predicted to add, from /get/data/resource_forecast (#1925),
// worded for the bars a switch that is off shows before it is turned on: one bar for the GPU
// memory (VRAM) and one for the main memory (RAM), what is in use now (the switches on, and a process
// a stop left running, #2136) with what this one adds stacked on it, the limit that leaves room for
// VRChat (safe mode's, #1971) and the memory's size.
// The part past the limit takes the warning color, the part past the whole memory the failure
// color. The CPU is a level and, beside chat reading, a warning: it does not add up as the
// memories do. The predictions are the core's (native/core/src/controller/resource_budget.rs):
// measured on one PC, a model that is not measured counted as nothing and said so.
import { formatBytes } from "../flow/gpuMemory.ts";
import type { Translate } from "../flow/flowText.ts";
import { FEATURE_SWITCH_IDS, type FeatureSwitchId } from "../catalog/index.ts";
import { boolean, codec, count, nullable, object, oneOf, type Check } from "../ipc/codecs/decode.ts";
import type { MemoryKind } from "./resourceUsage.ts";

export type CpuLoad = "light" | "medium" | "heavy";
export const CPU_LOADS: readonly CpuLoad[] = ["light", "medium", "heavy"];

export interface ForecastMemory {
    size: number;
    line: number;
}

export interface FeatureForecast {
    on: boolean;
    adds: Record<MemoryKind, number>;
    // Every model the switch would load is measured; otherwise `adds` leaves some out.
    measured: boolean;
    cpu: CpuLoad;
    // Turning it on would run it beside chat reading, where the CPU rose most.
    with_chat_reading: boolean;
}

export interface ResourceForecast {
    state: "measuring" | "ready";
    vram: ForecastMemory | null;
    ram: ForecastMemory | null;
    in_use: (Record<MemoryKind, number> & { measured: boolean }) | null;
    features: Record<FeatureSwitchId, FeatureForecast> | null;
}

const memory = object({ size: count, line: count });
const feature = object({
    on: boolean,
    adds: object({ vram: count, ram: count }),
    measured: boolean,
    cpu: oneOf(CPU_LOADS, "a CPU level"),
    with_chat_reading: boolean,
});

export const resourceForecastShape: Check = object({
    state: oneOf(["measuring", "ready"], "the state of a forecast"),
    vram: nullable(memory),
    ram: nullable(memory),
    in_use: nullable(object({ vram: count, ram: count, measured: boolean })),
    features: nullable(object(Object.fromEntries(FEATURE_SWITCH_IDS.map(id => [id, feature])))),
});

const forecastCodec = codec<ResourceForecast>(resourceForecastShape);

// The switches as the window shows them: on or off, null while one is on its way to either. A
// switch whose state is not known yet (a voice switch before the core says it) is left out.
export type ShownSwitches = Partial<Record<FeatureSwitchId, boolean | null>>;

// Whether the forecast is of the same moment as safe mode's hold of `id` (#1971) and as the
// switches the window shows: the hold's total and limit are this forecast's for that memory, and
// each switch shown on or off is so in the forecast. Both are the core's sums of the same
// predictions (resource_budget.rs), but the hold is sent when it changes and the forecast is read
// every 2 s, so for a moment after a switch turns on or off the two can say different things, and
// the other memory's figures with them (a switch with nothing on the held memory, as translation
// on the CPU, changes the hold not at all). A switch on its way leaves no such forecast, as the
// core may count it either way.
export const forecastAgrees = (forecast: ResourceForecast | null | undefined, id: FeatureSwitchId,
    hold: { resource: MemoryKind; predicted_bytes: number; limit_bytes: number }, shown: ShownSwitches): boolean => {
    if (forecast?.state !== "ready" || !forecast.in_use || !forecast.features) return false;
    const { features } = forecast;
    const memory = forecast[hold.resource], own = features[id];
    const switches = FEATURE_SWITCH_IDS.every(each => shown[each] === undefined || shown[each] === features[each]?.on);
    return switches && !!memory && !!own && memory.line === hold.limit_bytes
        && forecast.in_use[hold.resource] + own.adds[hold.resource] === hold.predicted_bytes;
};

// The answer as the bars may trust it, or null when it is not one.
export const readResourceForecast = (answer: unknown): ResourceForecast | null => {
    const decoded = forecastCodec.decode(answer);
    return decoded.ok ? decoded.value : null;
};

// How the switches on and this one stand against a memory's lines: within the limit, past it, or
// past the whole memory.
export type ForecastVerdict = "within" | "over_line" | "past";

// A piece of a forecast bar: what is on (and the part of it past the whole memory, if it ever is),
// and what this switch adds below the limit, between the limit and the whole memory, or past the
// whole memory. Shares of the bar's width.
export type ForecastTone = "in_use" | "in_use_past" | "candidate" | "over_line" | "past";
export interface ForecastSegment {
    key: string;
    tone: ForecastTone;
    share: number;
}

export interface ForecastBar {
    kind: MemoryKind;
    name: string;
    segments: ForecastSegment[];
    // Where the limit and the whole memory are, as shares of the bar's width: the whole memory is
    // the bar's end unless the total runs past it. No limit when it leaves nothing (a deduction of 0).
    line_at: number | null;
    capacity_at: number;
    // The legend: what is on, what this switch adds (or why it adds nothing that is known), the
    // total when it adds some, the limit and the whole memory.
    in_use: string;
    adds: string;
    total: string | null;
    line: string | null;
    capacity: string;
    verdict: ForecastVerdict;
    verdict_text: string | null;
}

export interface ForecastView {
    title: string;
    bars: ForecastBar[];
    // What the figures leave out: models of the switches on that are not measured.
    notes: string[];
    cpu: string;
    with_chat_reading: string | null;
    // All of it in words, for the switch's description.
    said: string;
}

// The pieces of one bar: `in_use` and then `adds` from the left, split at the limit and at the
// whole memory, on a scale as wide as the memory or as the total when it is more.
export const forecastSegments = (inUse: number, adds: number, line: number, size: number): { segments: ForecastSegment[]; scale: number } => {
    const total = inUse + adds;
    const scale = Math.max(size, total, 1);
    const pieces: [string, ForecastTone, number][] = [
        ["in_use", "in_use", Math.min(inUse, size)],
        ["in_use_past", "in_use_past", Math.max(0, inUse - size)],
        ["candidate", "candidate", Math.max(0, Math.min(total, line) - inUse)],
        ["candidate_over_line", "over_line", Math.max(0, Math.min(total, size) - Math.max(inUse, line))],
        ["candidate_past", "past", Math.max(0, total - Math.max(inUse, size))],
    ];
    return { segments: pieces.filter(([, , value]) => value > 0).map(([key, tone, value]) => ({ key, tone, share: value / scale })), scale };
};

const verdictOf = (total: number, memory: ForecastMemory): ForecastVerdict =>
    total > memory.size ? "past" : total > memory.line ? "over_line" : "within";

// The bars, the notes and the CPU for `id` while it is off, or null when there is nothing to show:
// the sizes are still being read, the switch is on, or no memory's size is known.
export const forecastView = (forecast: ResourceForecast | null | undefined, id: FeatureSwitchId, t: Translate): ForecastView | null => {
    if (forecast?.state !== "ready" || !forecast.features || !forecast.in_use) return null;
    const own = forecast.features[id];
    const inUse = forecast.in_use;
    if (!own || own.on) return null;
    const bars: ForecastBar[] = [];
    for (const kind of ["vram", "ram"] as const) {
        const memory = forecast[kind];
        if (!memory) continue;
        const adds = own.adds[kind], used = inUse[kind], total = used + adds;
        const { segments, scale } = forecastSegments(used, adds, memory.line, memory.size);
        const verdict = adds > 0 ? verdictOf(total, memory) : "within";
        const limited = memory.line < memory.size;
        bars.push({
            kind,
            name: t(`resource_usage.memory.${kind}`),
            segments,
            line_at: limited ? memory.line / scale : null,
            capacity_at: memory.size / scale,
            in_use: t("resource_forecast.in_use", { amount: formatBytes(used) }),
            adds: adds > 0 ? t("resource_forecast.adds", { amount: formatBytes(adds) })
                : t(own.measured ? "resource_forecast.adds_none" : "resource_forecast.adds_unmeasured"),
            total: adds > 0 ? t("resource_forecast.total", { amount: formatBytes(total) }) : null,
            // The readout's words for the same limit (#1924).
            line: limited ? t("resource_usage.line", { line: formatBytes(memory.line), left: formatBytes(memory.size - memory.line) }) : null,
            capacity: t("resource_forecast.capacity", { size: formatBytes(memory.size) }),
            verdict,
            verdict_text: verdict === "within" ? null : t(`resource_forecast.verdict.${verdict}`),
        });
    }
    if (bars.length === 0) return null;
    const notes: string[] = [];
    // What this switch adds leaves a model out when it adds some and is not all measured; when it
    // adds nothing known, its legend says so instead.
    if (!own.measured && bars.some(bar => own.adds[bar.kind] > 0)) notes.push(t("resource_forecast.partial_adds"));
    if (!inUse.measured) notes.push(t("resource_forecast.partial_in_use"));
    const cpu = t("resource_forecast.cpu", { level: t(`resource_forecast.cpu_level.${own.cpu}`) });
    const with_chat_reading = own.with_chat_reading ? t("resource_forecast.with_chat_reading") : null;
    const title = t("resource_forecast.title");
    const separator = t("resource_usage.separator");
    const said = [
        title,
        ...bars.map(bar => [bar.name, bar.in_use, bar.adds, bar.total, bar.line, bar.capacity, bar.verdict_text].filter(Boolean).join(separator)),
        ...notes, cpu, with_chat_reading,
    ].filter(Boolean).join(" ");
    return { title, bars, notes, cpu, with_chat_reading, said };
};
