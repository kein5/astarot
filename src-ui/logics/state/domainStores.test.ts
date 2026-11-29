import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "vitest";

// The UI keeps its state one way (#1331): a domain makes its atoms with createDomainStore, and the
// settings and main switches with createAtomWithHook (store.ts). An atom made by hand in another
// module leaves out what the factory gives: its way back to the first values, the check of a polled
// snapshot and what it does when the core stops or starts.
const root = fileURLToPath(new URL("../../", import.meta.url));
const sources = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap(entry => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === "test" ? [] : sources(path);
    return /\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name) ? [path] : [];
});
// The modules that import jotai's atom itself, not only its type.
const makesAtoms = (source: string) => [...source.matchAll(/import\s*(type\s*)?\{([^}]*)\}\s*from\s*"jotai(?:\/vanilla)?"/g)]
    .some(([, onlyTypes, names]) => !onlyTypes && names.split(",").some(name => name.trim() === "atom"));

// The makers of atoms, and the derived atoms that read a domain's own (atom(get => ...)).
const MAKERS = ["logics/state/createDomainStore.ts", "logics/store.ts", "logics/translation/translationCatalogState.ts"];
// The modules that still make their atoms by hand: each moves onto createDomainStore in a later
// pull request of #1331, and leaves this list then.
const NOT_YET_MOVED = [
    "logics/setup/useFirstRunSetup.ts",
    "logics/support/useGpuCheck.ts",
    "logics/talk_ai/useTalkAiSession.ts",
    "logics/transcription/useRealtimeASR.ts",
    "logics/transcription/useTranscriptionCatalog.ts",
    "logics/translation/useTranslationCatalog.ts",
    "logics/voice/useModelDownloads.ts",
    "logics/voice/useSpeechServers.ts",
    "logics/voice/useStopVoice.ts",
    "logics/voice/useVcRuntimes.ts",
    "logics/voice/useVirtualMic.ts",
    "logics/voice/useVoiceAudition.ts",
    "logics/voice/useVoice.ts",
];

test("only the factories and the derived atoms make atoms with jotai's atom", () => {
    const found = sources(root).filter(path => makesAtoms(readFileSync(path, "utf8"))).map(path => relative(root, path).replaceAll("\\", "/")).sort();
    assert.deepEqual(found, [...MAKERS, ...NOT_YET_MOVED].sort());
});

test("the check finds atom among the names a module imports from jotai, over several lines too", () => {
    assert.equal(makesAtoms('import { atom, useAtom } from "jotai";'), true);
    assert.equal(makesAtoms('import {\n    atom,\n    getDefaultStore,\n} from "jotai";'), true);
    assert.equal(makesAtoms('import { atom } from "jotai/vanilla";'), true);
    assert.equal(makesAtoms('import type { atom } from "jotai";'), false);
    assert.equal(makesAtoms('import { useAtomValue } from "jotai";\nimport type { Atom } from "jotai";'), false);
    assert.equal(makesAtoms('import { atomWithReset } from "jotai/utils";'), false);
});
