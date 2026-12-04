import { requestCommand, sendCommand } from "../common/ipcClient.ts";
import { SAYS_REFUSAL, refusalOf, wasSent } from "../errors/featureRefusal.ts";
import { createDomainStore } from "../state/createDomainStore.ts";
import { normalizeVirtualMicStatus, normalizeVirtualMicResult, normalizeVirtualMicLevel } from "./virtualMic.ts";
import type { VirtualMicLevelReply, VirtualMicResult, VirtualMicResultReply, VirtualMicStatus, VirtualMicStatusReply } from "./virtualMic.ts";

// The test tone's phase, the output it plays on, its live level and its outcome.
export interface VirtualMicCheck {
    phase: "idle" | "running" | "done" | "failed";
    playback: string | null;
    level: number;
    result: VirtualMicResult | null;
    error: string | null;
}

const IDLE: VirtualMicCheck = { phase: "idle", playback: null, level: 0, result: null, error: null };
// The virtual microphone guide and its check on Windows (#321).
export const virtualMic = createDomainStore<{ notice: boolean | null; status: VirtualMicStatus | null; check: VirtualMicCheck; opened: boolean }>(
    "virtualMic", {
        // The engine's VIRTUAL_MIC_NOTICE_PENDING as sent (null: not known yet). Since #943 the guide
        // never opens by itself, so nothing reads it to open the guide.
        notice: null,
        // The cables found and the TTS output (null: not read yet).
        status: null,
        // The test tone's phase, its live level and its outcome.
        check: IDLE,
        // The user opened the guide (the first-run setup's row or the TTS settings).
        opened: false,
    });

const updateNotice = (value: unknown) => virtualMic.set("notice", value === true);
const updateStatus = (value: VirtualMicStatusReply) => virtualMic.set("status", normalizeVirtualMicStatus(value));
// Only the check under way moves the meter; a late level from an earlier one does not.
const updateLevel = (value: VirtualMicLevelReply) => {
    const level = normalizeVirtualMicLevel(value);
    if (!level) return;
    virtualMic.set("check", previous => previous.phase === "running" && previous.playback === level.playback
        ? { ...previous, level: level.level } : previous);
};
const updateResult = (value: VirtualMicResultReply) => {
    const result = normalizeVirtualMicResult(value);
    virtualMic.set("check", previous => previous.phase !== "running" ? previous
        : result ? { ...previous, phase: "done", level: 0, result, error: null }
            : { ...previous, phase: "failed", level: 0, error: "invalid" });
};
export const failCheck = (code: unknown) => {
    virtualMic.set("check", previous => previous.phase !== "running" ? previous
        : { ...previous, phase: "failed", level: 0, error: typeof code === "string" && code ? code : "failed" });
};

const refreshStatus = () => sendCommand("/get/data/virtual_mic_status");
// The check says its own refusal (errors/featureRefusal.ts); its result comes as the answer.
const startCheck = async (playback: unknown) => {
    // The store, not this render's value: a second press may come before the next render.
    if (virtualMic.get("check").phase === "running" || typeof playback !== "string") return false;
    virtualMic.set("check", { ...IDLE, phase: "running", playback });
    const reply = await requestCommand("/run/virtual_mic_test", { playback }, SAYS_REFUSAL);
    const refusal = refusalOf(reply), sent = wasSent(reply);
    if (refusal) failCheck(refusal.code);
    else if (!sent) failCheck("backend_unavailable");
    return sent;
};
const resetCheck = () => virtualMic.set("check", IDLE);

const openGuide = () => virtualMic.set("opened", true);
const closeGuide = () => { virtualMic.set("opened", false); virtualMic.set("check", IDLE); };

// Whether the user opened the guide stays as it was.
const reset = () => virtualMic.reset(["notice", "status", "check"]);
// The backend stopped: a check under way can no longer report.
const backendStopped = () => failCheck("backend_unavailable");

virtualMic.receive({
    "/get/data/virtual_mic_notice": updateNotice,
    "/set/disable/virtual_mic_notice": updateNotice,
    "/get/data/virtual_mic_status": updateStatus,
    "/run/virtual_mic_test": updateResult,
    "/run/virtual_mic_level": updateLevel,
});
virtualMic.lifecycle({ backendStopped, backendReady: reset });

export const useVirtualMic = () => ({
    notice: virtualMic.useValue("notice"), status: virtualMic.useValue("status"), check: virtualMic.useValue("check"), opened: virtualMic.useValue("opened"),
    updateNotice, updateStatus, updateLevel, updateResult, failCheck, refreshStatus, startCheck, resetCheck, openGuide, closeGuide, reset, backendStopped,
});
