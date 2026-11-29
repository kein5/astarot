import { invoke, Channel } from "@tauri-apps/api/core";
import { useEffect, useRef } from "react";

import { useStdoutToPython } from "@useStdoutToPython";
import { useReceiveRoutes } from "@useReceiveRoutes";
import { sessionRegistry, useStore_SelectableFontFamilyList, useStore_BackendStartupState, useStore_BackendStartupFailure, useStore_InitProgress } from "@store";
import { arrayToObject } from "@utils";
import { createSidecarSessionOwner } from "../../../logics/common/sidecarSession.ts";
import { createCoreBackendCommand } from "../../../logics/common/backendCommand.ts";
import { describeStartupFailure } from "../../../logics/common/startupPhase.ts";
import { useI18n } from "@useI18n";
import { useNotificationStatus, useIsBackendReady } from "@logics_common";
import type { SidecarSessionHandlers } from "../../../logics/common/sidecarSession.ts";

export const StartPythonController = () => {
    const { t } = useI18n();
    const { receiveRoutes, backendStopped } = useReceiveRoutes();
    const { showNotification_Error } = useNotificationStatus();
    const { updateIsBackendReady } = useIsBackendReady();
    const { updateBackendStartupState } = useStore_BackendStartupState();
    const { updateBackendStartupFailure } = useStore_BackendStartupFailure();
    const { updateInitProgress } = useStore_InitProgress();
    const { asyncFetchFonts } = useAsyncFetchFonts();
    const { asyncStdoutToPython } = useStdoutToPython();
    const handlers: SidecarSessionHandlers = {
        receiveRoutes,
        backendStopped,
        feedWatchdog: () => asyncStdoutToPython("/run/feed_watchdog"),
        beginStartup: () => {
            updateIsBackendReady(false);
            updateInitProgress(0);
        },
        setStartupState: (phase, detail) => {
            // A failed retry that could not stop the old attempt keeps the earlier reason.
            if (phase === "failed" && detail !== undefined) updateBackendStartupFailure(describeStartupFailure(detail));
            updateBackendStartupState(phase);
            if (phase === "failed" || phase === "stopped") updateIsBackendReady(false);
        },
        started: asyncFetchFonts,
        unexpectedExit: ({ code, signal }) => {
            console.error("sidecar exited", { code, signal });
            showNotification_Error(t("common_error.backend_stopped", { code: code ?? signal ?? "?" }),
                { hide_duration: null, category_id: "backend_stopped" });
        },
        stderr: line => {
            showNotification_Error(
                `${t("common_error.recovery_instructions")}\n${t("common_error.last_error_line")}: ${JSON.stringify(line)}`, { hide_duration: null }
            );
            console.error("stderr", line);
        },
    };
    // The session reads the handlers of the latest render.
    const handlersRef = useRef(handlers);
    handlersRef.current = handlers;

    useEffect(() => {
        sessionRegistry.backend_session_owner ??= createSidecarSessionOwner({
            store: sessionRegistry,
            // The Rust core, run inside the app (#285).
            createCommand: () => createCoreBackendCommand({
                invoke,
                Channel,
                newSessionId: () => crypto.randomUUID(),
            }),
            setInterval,
            clearInterval,
        });
        // StrictMode replay and genuine remounts attach to the same session.
        // Detach stops its timer only when the last controller leaves; a late
        // spawn cannot install a timer while no controller is mounted.
        return sessionRegistry.backend_session_owner.attach(() => handlersRef.current);
    }, []);

    return null;
};

// The installed fonts the appearance settings offer; the settings window (#1236) asks too.
export const useAsyncFetchFonts = () => {
    const { updateSelectableFontFamilyList } = useStore_SelectableFontFamilyList();
    const asyncFetchFonts = async (isCurrent: () => boolean) => {
        try {
            // The names of the installed font families (get_font_list, src-tauri/src/lib.rs): declared, not checked.
            let fonts = await invoke<string[]>("get_font_list");
            if (!isCurrent()) return;
            fonts = fonts.sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));
            updateSelectableFontFamilyList(arrayToObject(fonts));
        } catch (error) {
            if (isCurrent()) console.error("Error fetching fonts:", error);
        }
    };
    return { asyncFetchFonts };
};
