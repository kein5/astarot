import { getDefaultStore } from "jotai";
import { updateStore_IsVrctAvailable } from "@store";
import { registerReceivers } from "../state/domainReceivers.ts";

// Whether the built-in models the selected engines need are there. The engine
// reports it at startup (/run/enable_ai_models). What is missing is shown in the empty conversation,
// with a way to fetch it (logics/main/useSetupNeeds.ts), instead of a notice. Registered for the
// availability (domainReceivers.ts, #1326).
export const isVrctAvailable = {
    handleAiModelsAvailability: (is_ai_models_available: boolean) => { updateStore_IsVrctAvailable(is_ai_models_available); },
};
registerReceivers(getDefaultStore(), "isVrctAvailable", { "/run/enable_ai_models": isVrctAvailable.handleAiModelsAvailability });
