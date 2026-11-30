// The changes that apply only once ASTAROT starts again (#1533). The settings save as they change
// (#1111) and most apply at once; these wait for the next start, and the settings say so where they
// are changed and offer "Restart now".
//
// - translation_device: a processing device whose ONNX Runtime was set up during this run
//   (restart_required, native/core/src/controller/translation_onnx.rs). Translation runs on the
//   CPU until then.
// - vc_runtime: a runtime fetched while the current libraries are in use (the setup's
//   "restart_required" phase, #900). They are replaced at the next start.
export type RestartReason = "translation_device" | "vc_runtime";

export interface RestartSources {
    // The selected translation processing device, as the settings hold it.
    translationDevice?: unknown;
    // The runtimes' setup jobs, by runtime (useVcRuntimes' state.jobs).
    vcJobs?: Readonly<Record<string, { phase?: unknown } | undefined>> | null;
}

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null;

// The changes waiting for a restart, in the settings' order.
export const restartReasons = ({ translationDevice, vcJobs }: RestartSources): RestartReason[] => [
    ...(isRecord(translationDevice) && translationDevice.restart_required === true ? ["translation_device" as const] : []),
    ...(Object.values(vcJobs ?? {}).some(job => job?.phase === "restart_required") ? ["vc_runtime" as const] : []),
];
