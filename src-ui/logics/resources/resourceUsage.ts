// What the app uses of the PC now, from /get/data/resource_usage (#1924), worded for the readout
// at the foot of the main window's rail, its breakdown, the VR window and the hexagram. The core
// reads it only while a window asks (ResourceUsageController): the main memory (RAM) and the GPU
// memory (VRAM) in bytes, each with the app's use by part, the memory's size, how much of it every
// program uses and the budget line, the size less what is left for VRChat and the rest of the PC
// (RESOURCE_BUDGET_DEDUCTION_GIB, as safe mode draws it, #1971); the processor (CPU) in percent of
// every processor the PC has.
import { formatBytes, type AppPart } from "../flow/gpuMemory.ts";
import type { Translate } from "../flow/flowText.ts";
import type { CompanionResources } from "../companion/bridge.ts";
import { codec, count, nullable, number, object, oneOf, string, type Check } from "../ipc/codecs/decode.ts";

export type ResourceState = "measuring" | "ready" | "unsupported" | "failed";
// How the app stands, for the readout's colour (the core's Level): within its lines; past a budget
// line, so that it may take what VRChat needs; or a memory nearly full, whoever fills it.
export type ResourceLevel = "within" | "over_line" | "nearly_full";
export type PartShares = Record<AppPart, number>;

export interface ResourceMemory {
    app: PartShares;
    size: number | null;
    used: number | null;
    line: number | null;
}

export interface ResourceUsage {
    state: ResourceState;
    age_ms: number | null;
    ram: ResourceMemory | null;
    // The separate GPU with the most memory, the one safe mode's line is drawn for; null without one.
    vram: { gpu: string | null; memory: ResourceMemory } | null;
    cpu: PartShares | null;
    level: ResourceLevel | null;
}

// How often the readout asks while the main window or the VR panel shows it, and while only the
// hexagram does. The core reads at most once every 1.5 s, whoever asks.
export const RESOURCE_POLL_MS = 2000;
export const RESOURCE_POLL_HEXAGRAM_MS = 5000;

// How often the readout is read, in ms, by what shows it now: the main window in sight, the VR
// panel on, the hexagram on. null: nothing shows it, and it is not read.
export const resourcePollEvery = ({ mainWindow, vrPanel, hexagram }: { mainWindow: boolean; vrPanel: boolean; hexagram: boolean }): number | null =>
    mainWindow || vrPanel ? RESOURCE_POLL_MS : hexagram ? RESOURCE_POLL_HEXAGRAM_MS : null;

// An older reading was taken before the readout was shown again, or the core stopped answering: it
// is not shown, and the readout says it is measuring until a new one comes. Longer than the
// hexagram's poll, whose answers are always that old.
export const RESOURCE_STALE_MS = 12000;

export const PARTS: readonly AppPart[] = ["speech", "conversion", "other"];
const STATES: readonly ResourceState[] = ["measuring", "ready", "unsupported", "failed"];
export const LEVELS: readonly ResourceLevel[] = ["within", "over_line", "nearly_full"];

const bytes: Check = count;
const parts = (check: Check): Check => object({ speech: check, conversion: check, other: check });
const memory = object({ app: parts(bytes), size: nullable(bytes), used: nullable(bytes), line: nullable(bytes) });

// The answer's shape, which the VR panel holds the mirrored value to as well.
export const resourceUsageShape: Check = object({
    state: oneOf(STATES, "the state of a reading"),
    age_ms: nullable(count),
    ram: nullable(memory),
    vram: nullable(object({ gpu: nullable(string), memory })),
    cpu: nullable(parts(number)),
    level: nullable(oneOf(LEVELS, "a level")),
});

const usage = codec<ResourceUsage>(resourceUsageShape);

// A reading too old to show: measuring, without a figure.
export const staleReading = (age_ms: number | null): ResourceUsage =>
    ({ state: "measuring", age_ms, ram: null, vram: null, cpu: null, level: null });

// The answer as the readout may trust it, or null when it is not one. A reading left from the last
// time the readout was shown says that it is measuring.
export const readResourceUsage = (answer: unknown): ResourceUsage | null => {
    const decoded = usage.decode(answer);
    if (!decoded.ok) return null;
    const value = decoded.value;
    return value.age_ms !== null && value.age_ms > RESOURCE_STALE_MS ? staleReading(value.age_ms) : value;
};

// The same reading, whatever its age: the readout is drawn again only when what it shows changes.
export const sameReading = (a: ResourceUsage | null | undefined, b: ResourceUsage | null | undefined): boolean =>
    JSON.stringify(a && { ...a, age_ms: null }) === JSON.stringify(b && { ...b, age_ms: null });

const total = (shares: PartShares): number => PARTS.reduce((sum, part) => sum + shares[part], 0);

export type MemoryKind = "vram" | "ram";

// A piece of a memory's bar: a part of the app, or what every other program uses, as a share of
// the memory's size (0 to 1).
export interface UsageSegment {
    part: AppPart | "others";
    share: number;
}

// One memory as the breakdown shows it.
export interface MemoryRow {
    kind: MemoryKind;
    // The memory's name, and the GPU's for the GPU memory.
    name: string;
    device: string | null;
    // What the app uses, in all.
    app: string;
    // The app's parts it uses, each worded, in the order of the bar.
    parts: { part: AppPart; text: string }[];
    // What every other program uses, worded; null when the OS does not say or it is none.
    others: string | null;
    // How much every program uses of the memory's size; null when the OS does not say.
    whole: string | null;
    // The budget line and what it leaves for VRChat and the rest of the PC; null without a size.
    line: string | null;
    segments: UsageSegment[];
    // Where the line is, as a share of the size; null without one.
    line_at: number | null;
    over_line: boolean;
    nearly_full: boolean;
}

export interface CpuRow {
    total: string;
    parts: { part: AppPart; text: string }[];
}

// The whole breakdown: what the readout says while it has no numbers, each memory and the CPU.
export interface ResourceView {
    state: ResourceState;
    level: ResourceLevel | null;
    rows: MemoryRow[];
    cpu: CpuRow | null;
}

// A memory whose whole use reaches 19 in 20 of its size is nearly full (the core's NEARLY_FULL).
const nearlyFull = (memory: ResourceMemory): boolean =>
    memory.used !== null && memory.size !== null && memory.size > 0 && memory.used * 20 >= memory.size * 19;

// A percent as the readout shows it: whole from 10, one decimal below.
export const formatPercent = (percent: number): string => {
    const tenths = Math.round(percent * 10) / 10;
    return tenths >= 10 ? `${Math.round(percent)}%` : `${tenths.toFixed(1)}%`;
};

const memoryRow = (kind: MemoryKind, memory: ResourceMemory, device: string | null, t: Translate): MemoryRow => {
    const app = total(memory.app);
    const size = memory.size;
    const share = (value: number) => (size !== null && size > 0 ? Math.min(1, Math.max(0, value / size)) : 0);
    const segments: UsageSegment[] = size === null ? [] : PARTS.filter(part => memory.app[part] > 0)
        .map(part => ({ part, share: share(memory.app[part]) }));
    if (size !== null && memory.used !== null && memory.used > app) segments.push({ part: "others", share: share(memory.used - app) });
    return {
        kind,
        name: t(`resource_usage.memory.${kind}`),
        device,
        app: formatBytes(app),
        parts: PARTS.filter(part => memory.app[part] > 0)
            .map(part => ({ part, text: t(`resource_usage.part.${part}`, { amount: formatBytes(memory.app[part]) }) })),
        others: memory.used !== null && memory.used > app ? t("resource_usage.others", { amount: formatBytes(memory.used - app) }) : null,
        whole: memory.used !== null && size !== null ? t("resource_usage.whole", { used: formatBytes(memory.used), size: formatBytes(size) }) : null,
        line: memory.line !== null && size !== null
            ? t("resource_usage.line", { line: formatBytes(memory.line), left: formatBytes(size - memory.line) }) : null,
        segments,
        line_at: memory.line !== null && size !== null && size > 0 ? share(memory.line) : null,
        over_line: memory.line !== null && app > memory.line,
        nearly_full: nearlyFull(memory),
    };
};

export const resourceView = (usage: ResourceUsage | null | undefined, t: Translate): ResourceView => {
    if (!usage) return { state: "measuring", level: null, rows: [], cpu: null };
    const rows: MemoryRow[] = [];
    if (usage.vram) rows.push(memoryRow("vram", usage.vram.memory, usage.vram.gpu?.slice(0, 128) ?? null, t));
    if (usage.ram) rows.push(memoryRow("ram", usage.ram, null, t));
    const cpu = usage.cpu && {
        total: formatPercent(total(usage.cpu)),
        parts: PARTS.filter(part => (usage.cpu as PartShares)[part] > 0)
            .map(part => ({ part, text: t(`resource_usage.part.${part}`, { amount: formatPercent((usage.cpu as PartShares)[part]) }) })),
    };
    return { state: usage.state, level: usage.level, rows, cpu };
};

// The short readout of the rail and the hexagram: each figure with its name, and the level.
export interface ResourceGlance {
    level: ResourceLevel | null;
    figures: { kind: MemoryKind | "cpu"; label: string; value: string }[];
    // The one figure the hexagram shows: the GPU memory, else the main memory.
    main: { kind: MemoryKind; label: string; value: string } | null;
    // All of it in words, for a screen reader and the tooltip.
    label: string;
}

export const resourceGlance = (usage: ResourceUsage | null | undefined, t: Translate): ResourceGlance => {
    const title = t("resource_usage.title");
    if (usage?.state !== "ready") {
        const state = t(`resource_usage.state.${usage?.state ?? "measuring"}`);
        return { level: null, figures: [], main: null, label: `${title}: ${state}` };
    }
    const figures: ResourceGlance["figures"] = [];
    if (usage.vram) figures.push({ kind: "vram", label: t("resource_usage.short.vram"), value: formatBytes(total(usage.vram.memory.app)) });
    if (usage.ram) figures.push({ kind: "ram", label: t("resource_usage.short.ram"), value: formatBytes(total(usage.ram.app)) });
    if (usage.cpu) figures.push({ kind: "cpu", label: t("resource_usage.short.cpu"), value: formatPercent(total(usage.cpu)) });
    const memoryFigure = figures.find(figure => figure.kind !== "cpu");
    const main = memoryFigure ? { kind: memoryFigure.kind as MemoryKind, label: memoryFigure.label, value: memoryFigure.value } : null;
    const level = usage.level ? t(`resource_usage.level.${usage.level}`) : null;
    const said = figures.map(figure => `${figure.label} ${figure.value}`).join(t("resource_usage.separator"));
    const label = `${title}: ${[said, level].filter(Boolean).join(t("resource_usage.separator"))}`;
    return { level: usage.level, figures, main, label };
};

// What the hexagram is sent (src-tauri/src/companion.rs, Resources): its one figure with its name,
// and the level, which colors its rings.
export const companionResources = (usage: ResourceUsage | null | undefined, t: Translate): CompanionResources => {
    const glance = resourceGlance(usage, t);
    return { value: glance.main ? `${glance.main.label} ${glance.main.value}` : "", level: glance.level };
};
