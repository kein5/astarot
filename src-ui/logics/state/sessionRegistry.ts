import type { SidecarSessionOwner, SidecarSessionStore } from "../common/sidecarSession.ts";

// The core's run as this window knows it (#1331): the owner that starts and retries it, the
// session it is in, the child process of that session, and whether the run has ended
// (sidecarSession.ts writes them). Each window has its own: the main window owns the run, and the
// settings window writes its requests to it (settingsView.ts, #1325) and has no owner.
export interface SessionRegistry extends SidecarSessionStore {
    backend_session_owner: SidecarSessionOwner | null;
}

export const sessionRegistry: SessionRegistry = {
    backend_subprocess: null,
    backend_session: null,
    backend_session_owner: null,
};
