import { useEffect, useRef } from "react";
import { useLanguageSettings, useMainFunction } from "@logics_main";
import { useVr } from "@logics_configs";
import { voiceActions } from "../../../logics/voice/voiceActions.ts";
import { avatarControlActions, runAvatarControl, type AvatarControlActions } from "../../../logics/avatarParameters/avatarParameters.ts";

// What the main window does for a button of the user's avatar (#382): the translation switch, the
// text to speech switch (its own handler, with its checks and notices, as its hotkey uses) and the
// single-line captions, or the language of the user or of the other person in the preset in use.
// The core hears the button and says which (/run/avatar_parameter_control); only this window acts on
// it, with the state of the moment it arrives.
export const AvatarParametersController = () => {
    const { toggleTranslation } = useMainFunction();
    const { toggleIsEnabledOverlaySmallLog } = useVr();
    const { setSelectedYourLanguages, setSelectedTargetLanguages } = useLanguageSettings();
    const actions: AvatarControlActions = {
        toggleTranslation,
        toggleTts: voiceActions.toggleTts,
        toggleCaptions: toggleIsEnabledOverlaySmallLog,
        setYourLanguage: language => setSelectedYourLanguages(language),
        setTargetLanguage: language => setSelectedTargetLanguages({ ...language, target_key: "1" }),
    };
    const latest = useRef(actions);
    latest.current = actions;
    useEffect(() => {
        avatarControlActions.run = payload => runAvatarControl(payload, { ...latest.current, toggleTts: voiceActions.toggleTts });
        return () => { avatarControlActions.run = null; };
    }, []);
    return null;
};
