import { useEffect } from "react";
import { watchVoiceSwitchErrors } from "../../../logics/voice/useVoiceControls.ts";

// Says the refusals and failures of the text to speech and voice changer switches (#1329), however
// they were pressed: on the main page, by a hotkey or from the tray. Only the main window presses
// them, so only it watches, from its first frame (useVoiceControls.ts).
export const VoiceSwitchNoticesController = () => {
    useEffect(() => watchVoiceSwitchErrors(), []);
    return null;
};
