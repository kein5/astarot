// What the first-run setup prepares for the uses chosen in its first step (#1572; 3.2 and 3.5 of
// docs/design/information-architecture/usage-presets-review-2026-11-30.md, decisions ★1 (a) and
// ★6 (a)), and the display settings it may offer to turn on.
//
// Pure: the setup's dialog (FirstRunSetupController.tsx, FirstRunUsesStep.tsx) and the tests read
// the same helpers. Nothing here changes a setting; the dialog does, and only what the user ticks.

import { isSpecificPick, isSwitchShown, isTabShown, pickedPresets } from "../configs/usagePresets.ts";

// What the setup looks for and offers, by the switches and pages the uses show.
export interface SetupFocus {
    // Speech recognition's model: Mic input or Listening is among the uses.
    readonly recognition: boolean;
    // The local translation's model.
    readonly translation: boolean;
    // Text to speech's model.
    readonly speech: boolean;
    // The voice changer: the setup points to its page, where its runtime and voice are set up.
    readonly rvc: boolean;
    // Chat reading: the setup points to its models.
    readonly ocr: boolean;
    // The microphone: Mic input or the voice changer.
    readonly mic: boolean;
    // VRChat's chatbox (OSC): the uses that send there.
    readonly vrchat: boolean;
    // The virtual microphone cable: text to speech or the voice changer speak through it.
    readonly virtualMic: boolean;
    // Text to speech's model starts at the one recommended for the UI's language, not at "do not
    // install": the silent use speaks by it. Its download still waits for the consent.
    readonly preselectSpeech: boolean;
}

// "Everything", or uses not known yet: everything is looked for, as before the uses were asked.
const EVERYTHING: SetupFocus = Object.freeze({
    recognition: true, translation: true, speech: true, rvc: true, ocr: true, mic: true, vrchat: true, virtualMic: true, preselectSpeech: false,
});

export const setupFocus = (presets: unknown): SetupFocus => {
    const picked = pickedPresets(presets);
    if (!isSpecificPick(picked)) return EVERYTHING;
    const shown = (id: string) => isSwitchShown(picked, id);
    const rvc = shown("rvc"), speech = shown("tts");
    return Object.freeze({
        recognition: shown("transcription_send") || shown("transcription_receive"),
        translation: shown("translation"),
        speech,
        rvc,
        ocr: shown("ocr"),
        mic: shown("transcription_send") || rvc,
        vrchat: isTabShown(picked, "vrchat"),
        virtualMic: speech || rvc,
        preselectSpeech: picked.includes("nonverbal"),
    });
};

// Display settings the setup may offer for the place and the uses chosen (★1 (a)): shown, never
// sent, and they open no microphone. Offered behind one checkbox the user ticks, never applied
// silently, and only those that would change something.
export type DisplayDefault = "desktop_captions" | "vr_captions" | "larger_text";

// The legibility captions and reading support offers (3.2.4): the desktop captions' size and
// opacity, and the size of the whole window.
export const LARGER_TEXT = Object.freeze({ font_size: 36, opacity: 0.8, ui_scaling: 120 });

export interface DisplayNow {
    readonly desktopCaptions: unknown;
    readonly vrCaptions: unknown;
    readonly uiScaling: unknown;
    readonly desktopSettings: unknown;
}

const numberAt = (value: unknown, key: string): number | null => {
    const field = typeof value === "object" && value !== null ? Reflect.get(value, key) : undefined;
    return typeof field === "number" && Number.isFinite(field) ? field : null;
};

export const displayDefaults = (environment: string, presets: unknown, now: DisplayNow): DisplayDefault[] => {
    const picked = pickedPresets(presets);
    const desktop = environment !== "vr", vr = environment !== "desktop";
    const offered: DisplayDefault[] = [];
    if (desktop && now.desktopCaptions !== true) offered.push("desktop_captions");
    if (vr && now.vrCaptions !== true) offered.push("vr_captions");
    if (picked?.includes("accessibility")) {
        const scaling = typeof now.uiScaling === "number" ? now.uiScaling : null;
        const size = numberAt(now.desktopSettings, "font_size"), opacity = numberAt(now.desktopSettings, "opacity");
        const smaller = (scaling !== null && scaling < LARGER_TEXT.ui_scaling)
            || (desktop && ((size !== null && size < LARGER_TEXT.font_size) || (opacity !== null && opacity < LARGER_TEXT.opacity)));
        if (smaller) offered.push("larger_text");
    }
    return offered;
};
