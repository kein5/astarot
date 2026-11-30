import { deviceOptionsToObject, arrayToObject, arrayToIdLabel, transformToIndexedArray } from "../../utils.ts";
import type { DeviceOption } from "../../utils.ts";
import type { AtomState, UpdateOptions } from "@store";
import type { SettingLogicsEntry } from "./useSettingsLogics.ts";
import type { CustomWeightStatus, DownloadedWeights, SettingResponseTransform, WeightDownloadProgress, WeightDownloaded,
    WeightTypeStatus } from "./settingTypes.ts";

// The answers of the core a setting takes (#1326): the endpoints its template has (settingRoutes)
// and the function that takes each (settingAnswers), named as the IPC reference names it
// ("updateFromBackendMicThreshold", docs/spec/reference/ipc-endpoints.md). The settings register
// them for their category (ui_config_setter.ts); the category's hook gives the same functions
// (useSettingsLogics.ts).

// The setting's update: the value, or a function of the setting's state that gives it.
export type SettingUpdate = (payload: unknown, options?: UpdateOptions) => void;

// A function that takes an answer: the value is what the core sent, checked by the transform.
export type SettingAnswer = (payload: never) => void;

type WeightList = AtomState<readonly WeightTypeStatus[]>;

const isRecord = (value: unknown): value is Readonly<Record<string, unknown>> => typeof value === "object" && value !== null;
const isDeviceOption = (value: unknown): value is DeviceOption => isRecord(value)
    && (typeof value.id === "string" || typeof value.id === "number") && typeof value.label === "string";
const isPropertyKey = (value: unknown): value is PropertyKey => typeof value === "string" || typeof value === "number" || typeof value === "symbol";

// The backend's list, checked before a transform reads it. A list is all the backend sends here.
const listOf = <T>(payload: unknown, isItem: (item: unknown) => item is T, transformName: string): T[] => {
    if (!Array.isArray(payload)) throw new TypeError(`[transformResponse] ${transformName} expects a list.`);
    const items: T[] = [];
    for (const item of payload) {
        if (!isItem(item)) throw new TypeError(`[transformResponse] ${transformName} got an item it cannot read.`);
        items.push(item);
    }
    return items;
};
const isAnything = (item: unknown): item is unknown => true;

export const transformResponse = (transformName: SettingResponseTransform | null, payload: unknown): unknown => {
    if (!transformName) return payload;

    switch (transformName) {
        case "deviceOptionsToObject":
            return deviceOptionsToObject(listOf(payload, isDeviceOption, transformName));
        case "arrayToObject":
            return arrayToObject(listOf(payload, isPropertyKey, transformName));
        case "arrayToIdLabel":
            return arrayToIdLabel(listOf(payload, isAnything, transformName));
        case "transformToIndexedArray":
            return transformToIndexedArray(listOf(payload, isAnything, transformName));
        default:
            throw new Error(`[transformResponse] Unknown transform name: "${String(transformName)}". Please add it to the switch in settingAnswers.ts.`);
    }
};

// The templates whose setting saves a value, and so has setSuccess.
const SAVED = ["get_set", "get_set_delete", "toggle_enable_disable", "weight_download_status"];

// Each function is written in its object, under its name, so that it has that name (the routes'
// manifest names it so, routeManifest.test.ts).
// updateList is the update of a downloadable weight's list, which its download functions always
// change; it is the setting's update unless the caller says otherwise.
export const settingAnswers = (s: SettingLogicsEntry, update: SettingUpdate,
    updateList: (next: (old_status: WeightList) => WeightTypeStatus[]) => void = update): Readonly<Record<string, SettingAnswer>> => {
    const base = s.Base_Name;
    const transform = s.response_transform ?? null;
    // Every setting saves by itself without a "saved" notice (#1111).
    const take = (payload: unknown) => update(transformResponse(transform, payload));
    const answers: Record<string, SettingAnswer> = { [`updateFromBackend${base}`]: (payload: unknown) => { take(payload); } };
    if (SAVED.includes(s.logics_template_id)) Object.assign(answers, { [`setSuccess${base}`]: (payload: unknown) => { take(payload); } });
    if (s.logics_template_id === "get_set_delete") Object.assign(answers, { [`deleteSuccess${base}`]: (payload: unknown) => { take(payload); } });
    if (s.logics_template_id !== "weight_download_status") return answers;

    return { ...answers,
        [`updateDownloadProgress${base}`]: (payload: WeightDownloadProgress) => {
            updateList((old_status) => {
                return old_status.data.map((item) =>
                    payload.weight_type === item.id && item.is_pending
                        ? { ...item, job_id: payload.job_id, progress: payload.progress * 100 }
                        : item
                );
            });
        },
        [`updateDownloaded${base}`]: (downloaded_weight_type_status: DownloadedWeights) => {
            updateList((old_status) => {
                // Models the user added to the local translation (a translation catalog
                // entry, "user:<id>") are known only to the backend: they are listed after
                // the built-in ones, and leave when the backend drops them.
                const users = (id: string) => id.startsWith("user:");
                const known = old_status.data
                    .filter((item) => !users(item.id) || item.id in (downloaded_weight_type_status ?? {}))
                    .map((item) => ({
                        ...item,
                        is_downloaded: downloaded_weight_type_status[item.id] ?? item.is_downloaded,
                    }));
                const added = Object.entries(downloaded_weight_type_status ?? {})
                    .filter(([id]) => users(id) && !known.some(item => item.id === id))
                    .map(([id, is_downloaded]): CustomWeightStatus => ({ id, is_custom: true, is_downloaded: is_downloaded === true }));
                return [...known, ...added];
            });
        },
        [`pending${base}`]: (id: string) => {
            updateList((old_status) => {
                return old_status.data.map((item) =>
                    id === item.id
                        ? { ...item, is_pending: true, job_id: null }
                        : item
                );
            });
        },
        [`downloaded${base}`]: (payload: WeightDownloaded) => {
            const id = typeof payload === "string" ? payload : payload?.weight_type;
            updateList((old_status) => {
                return old_status.data.map((item) =>
                    id === item.id && (typeof payload === "string" || payload?.downloaded === true)
                        ? { ...item, is_downloaded: true, is_pending: false, progress: null }
                        : item
                );
            });
        },
    };
};

// The fields of a SETTINGS_ARRAY entry its routes are made from.
export interface RoutedSetting {
    Base_Name: string;
    base_endpoint_name: string;
    logics_template_id: string;
    ui_template_id: string;
    add_endpoint_run_array?: readonly string[];
}

// The endpoints a setting takes answers on, each with the name of the function that takes it, in
// the order the route table listed them. A downloadable weight's template names its get and set
// twice; the first of each is kept.
export const settingRoutes = (s: RoutedSetting): (readonly [endpoint: string, answer: string])[] => {
    const ep = s.base_endpoint_name, base = s.Base_Name;
    const routes: (readonly [string, string])[] = [];
    if (s.add_endpoint_run_array?.includes("from_backend")) routes.push([`/run/${ep}`, `updateFromBackend${base}`]);
    routes.push([`/get/data/${ep}`, `updateFromBackend${base}`]);
    if (s.logics_template_id === "get_set_delete") routes.push([`/delete/data/${ep}`, `deleteSuccess${base}`]);
    if (s.logics_template_id !== "get_list" && s.logics_template_id !== "get_only") routes.push([`/set/data/${ep}`, `setSuccess${base}`]);
    if (s.logics_template_id === "toggle_enable_disable" || s.ui_template_id === "toggle") {
        routes.push([`/set/enable/${ep}`, `setSuccess${base}`], [`/set/disable/${ep}`, `setSuccess${base}`]);
    }
    if (s.logics_template_id === "weight_download_status") {
        routes.push([`/get/data/selectable_${ep}_type_dict`, `updateDownloaded${base}`],
            [`/run/download_progress_${ep}`, `updateDownloadProgress${base}`],
            [`/run/downloaded_${ep}`, `downloaded${base}`],
            [`/run/pending_${ep}`, `pending${base}`],
            [`/run/download_${ep}`, `downloaded${base}`]);
    }
    return routes;
};
