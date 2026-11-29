import { avatarControlActions } from "./avatarParameters.ts";

// The route of /run/avatar_parameter_control (useReceiveRoutes.ts, #382): every window that runs
// the routes hears the notification, and only the main window has a handler to run it.
export const useAvatarParameterControl = () => ({
    runAvatarParameterControl: (payload: unknown) => { avatarControlActions.run?.(payload); },
});
