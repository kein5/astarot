import type { CaptionSource } from "./realtimeCaptionState";
import type { RealtimeAsrEndpointId, RealtimeAsrEndpoints, RealtimeAsrSettings, RealtimeAsrSourceSettings } from "./useRealtimeASR";

// Whether a source listens to the Device page's choice (#1510): follow_devices, or without it,
// whether no device is pinned (the core's follows_devices).
export const followsDevices = (row: RealtimeAsrSourceSettings): boolean => row.follow_devices ?? !row.endpoint;

// Which input the speech recognition on the PC (speech.cpp) listens to for a source (#1510). By
// default the Device page's own choice; an override under "Realtime captions" on the speech
// recognition page takes its place, and the Device page shows it beside its own choice.
//
// - devices: it listens to the Device page's choice (no override).
// - default: the override follows the system's default input or output.
// - device: the one chosen, by the name the list gives it.
// - missing: the one chosen is not in the list (disconnected).
// - unset: none chosen.
// null while the settings are not known.
export type RealtimeSourceInUse =
    { kind: "devices" } | { kind: "default" } | { kind: "device"; label: string } | { kind: "missing" } | { kind: "unset" } | null;

// The same identity as the speech recognition page's choice.
export const endpointKey = (endpoint: RealtimeAsrEndpointId | null | undefined) =>
    endpoint ? JSON.stringify([endpoint.cookie, endpoint.serial, endpoint.name, endpoint.media_class]) : "";

export const realtimeSourceInUse = (settings: RealtimeAsrSettings | null | undefined, endpoints: RealtimeAsrEndpoints | null | undefined,
    source: CaptionSource): RealtimeSourceInUse => {
    const chosen = settings?.[source];
    if (!chosen) return null;
    if (followsDevices(chosen)) return { kind: "devices" };
    if (!chosen.endpoint) return chosen.follow_default === false ? { kind: "unset" } : { kind: "default" };
    const row = endpoints?.[source]?.endpoints?.find(item => endpointKey(item.endpoint) === endpointKey(chosen.endpoint));
    if (!row) return { kind: "missing" };
    return { kind: "device", label: row.label || String(chosen.endpoint.name ?? "") };
};
