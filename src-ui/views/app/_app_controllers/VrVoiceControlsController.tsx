import { useEffect } from "react";
import { useAtomValue } from "jotai";
import { useStore_VrVoiceControls } from "@store";
import { vrVoiceControlsAtom } from "../../../logics/voice/useVoiceControls.ts";

// Keeps what the VR panel's launcher shows of the text to speech switch and the stop (#1314, V-4):
// the state the logic works out for every view of them (useVoiceControls.ts), put in the atom that
// goes to the panel with the rest of its state (vrPanelWire.ts).
export const VrVoiceControlsController = () => {
    const { updateVrVoiceControls } = useStore_VrVoiceControls();
    const controls = useAtomValue(vrVoiceControlsAtom);
    useEffect(() => { updateVrVoiceControls(controls); }, [controls]);
    return null;
};
