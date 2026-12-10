import type { LanguageMutationRequest } from "../../main/languageMutationCoordinator.ts";
import type { AtomState } from "../../store.ts";
import { anything, boolean, codec, count, listOf, mapOf, nullable, number, object, oneOf, optional, string } from "./decode.ts";
import type { Check, Decoded } from "./decode.ts";
import { ioFlowShape } from "./ioFlow.ts";
import { languageList, tabNo, targetLanguages, translationEngines, yourLanguages } from "./languageSettings.ts";
import { messageContent } from "./messages.ts";
import { vrPanelLayoutShape } from "./vrPanelLayout.ts";
import { resourceUsageShape } from "../../resources/resourceUsage.ts";

// The messages the main window and the VR panel send each other through the shell, which passes
// them on as they are (src-tauri/src/vr_panel_state.rs checks only who sends what, to whom). Each
// window takes another's message only in its shape: the VR panel has no error page to fall to, and
// the main window sends what the panel asks on to the core.

// --- What the main window mirrors to the panel (VrPanelSyncController.tsx -> VrApp.tsx) ---

// The state of an atom's value (AtomStatus in store.ts).
const ATOM_STATUSES: readonly string[] = ["ok", "pending", "error"];

// A row of the conversation log, as the main window keeps it: its id and its texts.
const logRow = object({ id: string, messages: messageContent });

// The atoms whose data the panel's windows take apart as they draw, by name. Each takes the main
// window's first value as well as what the core's answers make of it. The others are taken as any
// atom state: the panel reads them as they are.
const MIRRORED_DATA: Readonly<Record<string, Check>> = {
    VrPanelLayout: vrPanelLayoutShape,
    MessageLogs: listOf(logRow),
    IoFlow: nullable(ioFlowShape),
    SelectedPresetTabNumber: tabNo,
    SelectedYourLanguages: yourLanguages,
    SelectedTargetLanguages: targetLanguages,
    SelectedTranslationEngines: translationEngines,
    SelectableLanguageList: languageList,
    // The translators, each with whether it can be used now (translator_status in ui_configs.ts).
    TranslationEngines: listOf(object({ id: string, label: string, is_available: boolean })),
    // The language write under way and the panel's last one (languageMutations.ts).
    LanguageMutation: object({
        inFlight: nullable(object({ requestId: string, kind: string })),
        lastVrResult: nullable(object({ requestId: string, kind: string })),
        isResyncing: optional(boolean),
    }),
    // The text to speech switch and the stop, as the main window shows them (useVoiceControls.ts).
    VrVoiceControls: object({ tts: object({ on: boolean, pending: boolean }), stop: object({ offered: boolean, phase: string }) }),
    // The names of the user's own translation models, by weight.
    VrCustomTranslationModelNames: mapOf(string),
    // The route switches as the main window works them out (routes/routeSwitches.ts, #1077).
    VrRoutes: object({
        routes: mapOf(object({ on: boolean, translate: boolean, pending: boolean, block: nullable(string) })),
        preset: nullable(string),
        running: boolean,
        // The output volumes (#1837), in percent.
        volumes: object({ tts: number, rvc: number }),
    }),
    // What the app uses of the PC now (#1924), as the core answers it.
    ResourceUsage: nullable(resourceUsageShape),
};

// The names whose data is checked, for the tests.
export const MIRRORED_CHECKED: readonly string[] = Object.keys(MIRRORED_DATA);

// The value of one mirrored atom, by its name: an atom state ({ state, data }), and the data in its
// shape when the panel's windows take it apart.
export const mirroredState = (name: string, value: unknown): Decoded<AtomState<unknown>> =>
    codec<AtomState<unknown>>(object({ state: oneOf(ATOM_STATUSES, "the state of a value"), data: MIRRORED_DATA[name] ?? anything }), name)
        .decode(value);

// A change of the conversation log (vrPanelWire.encodeLogUpdate): its number, the change it
// follows (null: the whole log), the rows of that one it keeps and the rows it adds.
export const logUpdate = codec<{ seq: number; base: number | null; drop: number; keep: number; state: unknown; rows: unknown }>(object({
    seq: count, base: nullable(count), drop: count, keep: count, state: anything, rows: anything,
}), "log");

// --- What the panel asks of the main window (vrPanelSend.ts -> VrPanelSyncController.tsx) ---

// The pointer of a VR controller on the panel, in the panel's px, or null when it is off the panel
// (the core's /run/vr_panel_pointer, which the main window forwards, useVrPanelPointer.ts).
export const vrPanelPointer = codec<{ x: number; y: number } | null>(nullable(object({ x: number, y: number })), "pointer");

// A request the panel asks the main window to send for it. Its path is held to the relay list
// (vrPanelWire.isRelayAllowed) and its value is the core's to check. A language write carries the
// panel's own id for it, so that the main window can tell the panel how it went
// (languageMutationCoordinator.ts): one that names another window, or no id, is not the panel's.
export const vrPanelRequest = codec<{ path: unknown; value?: unknown; languageRequest?: LanguageMutationRequest }>(object({
    path: anything, value: anything,
    languageRequest: optional(object({ requestId: string, source: oneOf(["vr"], "the VR panel"), endpoint: string })),
}), "request");
