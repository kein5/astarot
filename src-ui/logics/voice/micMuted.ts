// Mute silences the app's voice, not the microphone's recognition (docs/spec/cross-cutting.md,
// "Stop and mute"). While it is on, Mic input that is on says that it still recognizes, on the
// main page, in the control panel and on the hexagram alike (#1529), so neither switch is taken
// for the other. No imports: the control panel's and the hexagram's pages read the key too.

// The words under Mic input, and its state in the panel and on the hexagram.
export const MIC_MUTED_KEY = "main_page.mic_input_muted";

// mute: the route's mute as useVoiceControls reads it, if known; mic: Mic input's switch as the
// store holds it.
export const micMuted = (mute: { readonly muted: boolean } | null | undefined, mic: { readonly data?: unknown } | null | undefined): boolean =>
    mute?.muted === true && mic?.data === true;
