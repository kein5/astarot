import { getDefaultStore } from "jotai";
import { registerReceivers } from "../state/domainReceivers.ts";
import { avatarControlActions } from "./avatarParameters.ts";

// /run/avatar_parameter_control (#382): every window that receives the core's lines hears it, and
// only the main window has a handler to run it. Registered for its route (domainReceivers.ts, #1326).
const runAvatarParameterControl = (payload: unknown) => { avatarControlActions.run?.(payload); };
registerReceivers(getDefaultStore(), "avatarParameterControl", { "/run/avatar_parameter_control": runAvatarParameterControl });

export const useAvatarParameterControl = () => ({ runAvatarParameterControl });
