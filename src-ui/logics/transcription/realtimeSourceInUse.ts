import type { CaptionSource } from "./realtimeCaptionState";
import type { RealtimeAsrEndpointId, RealtimeAsrEndpoints, RealtimeAsrSettings } from "./useRealtimeASR";

// Which input the speech recognition on the PC (speech.cpp) listens to for a source (#1510): the
// microphone or the output chosen under "Realtime captions" on the speech recognition page, which
// the Device page's choice does not set. The Device page shows it beside its own choice.
//
// - default: it follows the system's default input or output.
// - device: the one chosen, by the name the list gives it.
// - missing: the one chosen is not in the list (disconnected).
// - unset: none chosen.
// null while the settings are not known.
export type RealtimeSourceInUse = { kind: "default" } | { kind: "device"; label: string } | { kind: "missing" } | { kind: "unset" } | null;

// The same identity as the speech recognition page's choice.
export const endpointKey = (endpoint: RealtimeAsrEndpointId | null | undefined) =>
    endpoint ? JSON.stringify([endpoint.cookie, endpoint.serial, endpoint.name, endpoint.media_class]) : "";

export const realtimeSourceInUse = (settings: RealtimeAsrSettings | null | undefined, endpoints: RealtimeAsrEndpoints | null | undefined,
    source: CaptionSource): RealtimeSourceInUse => {
    const chosen = settings?.[source];
    if (!chosen) return null;
    if (!chosen.endpoint) return chosen.follow_default === false ? { kind: "unset" } : { kind: "default" };
    const row = endpoints?.[source]?.endpoints?.find(item => endpointKey(item.endpoint) === endpointKey(chosen.endpoint));
    if (!row) return { kind: "missing" };
    return { kind: "device", label: row.label || String(chosen.endpoint.name ?? "") };
};
