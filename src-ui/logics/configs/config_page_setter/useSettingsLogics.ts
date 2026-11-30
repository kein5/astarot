import { useState, useEffect, useCallback, useMemo, useRef } from "react";
import { getStoreHook } from "@store";
import type { AtomState, UpdateOptions } from "@store";
import { useStdoutToPython } from "@useStdoutToPython";
import type { StdoutResult, WriteOptions } from "@useStdoutToPython";
import { useI18n } from "@useI18n";

import { INLINE } from "../../errors/inlineSave.ts";
import { useSaveMachine } from "../useSaveMachine.ts";
import { saveFailureText } from "../saveMachine.ts";
import type { SettingLogicsTemplateId } from "../../common/initializationFields.ts";
import type { ConfigFunctions, SettingResponseTransform, SettingRunDirection, WeightTypeStatus } from "./settingTypes.ts";
import { settingAnswers } from "./settingAnswers.ts";

// The fields of a SETTINGS_ARRAY entry this hook reads.
export interface SettingLogicsEntry {
    Category: string;
    Base_Name: string;
    logics_template_id: SettingLogicsTemplateId;
    base_endpoint_name: string;
    add_endpoint_run_array?: readonly SettingRunDirection[];
    response_transform?: SettingResponseTransform;
}

// The fields made for the settings, named after them (currentX, setX, ...). createCategoryHook
// (ui_config_setter.ts) gives them their types.
export type SettingFields = Record<string, unknown>;

type Update = (payload: unknown, options?: UpdateOptions) => void;
type WeightList = AtomState<readonly WeightTypeStatus[]>;

// The store hook's functions, as the registry gives them (getStoreHook).
const isUpdate = (value: unknown): value is Update => typeof value === "function";
const isRecord = (value: unknown): value is Readonly<Record<string, unknown>> => typeof value === "object" && value !== null;

export const useSettingsLogics = (settingsArray: readonly SettingLogicsEntry[], Category: string): { settings: SettingFields } => {
    const { asyncStdoutToPython } = useStdoutToPython();

    const filtered = settingsArray.filter((s) => s.Category === Category);
    const result: SettingFields = {};


    for (const s of filtered) {
        const base = s.Base_Name;
        const storeHook = getStoreHook(base);

        if (!storeHook) {
            console.warn(`[useSettingsLogics] store hook not found for ${base}`);
            continue;
        }

        const store = storeHook();

        const currentKey = `current${base}` as const;
        const updateKey = `update${base}` as const;
        const pendingKey = `pending${base}` as const;

        const current = store[currentKey];
        const update = store[updateKey];
        const pending = store[pendingKey];
        const updateValue = isUpdate(update) ? update : null;
        // The download functions below always change the list; the store hook always has update.
        const updateList = (next: (old_status: WeightList) => WeightTypeStatus[]) => {
            if (!updateValue) throw new TypeError(`[useSettingsLogics] ${updateKey} is not a function`);
            updateValue(next);
        };

        const currentExportName = `current${base}`;
        const updateExportName = `update${base}`;
        const getExportName = `get${base}`;
        const setExportName = `set${base}`;
        const deleteExportName = `delete${base}`;
        const toggleExportName = `toggle${base}`;

        const runExportName = `runSuccess${base}`;

        // To use by UI------------------------------------
        const buildGet = () => {
            return (): Promise<StdoutResult> => {
                pending();
                return asyncStdoutToPython(`/get/data/${s.base_endpoint_name}`);
            };
        };

        // `write`: what the write says of itself, which a field that says its own refusal passes on (#1328).
        const buildSet = () => {
            return (value?: unknown, write?: WriteOptions): Promise<StdoutResult> => {
                pending();
                const endpoint = `/set/data/${s.base_endpoint_name}`;
                return write ? asyncStdoutToPython(endpoint, value, undefined, undefined, write) : asyncStdoutToPython(endpoint, value);
            };
        };

        const buildDelete = () => {
            return (value?: unknown, write?: WriteOptions): Promise<StdoutResult> => {
                pending();
                const endpoint = `/delete/data/${s.base_endpoint_name}`;
                return write ? asyncStdoutToPython(endpoint, value, undefined, undefined, write) : asyncStdoutToPython(endpoint, value);
            };
        };

        const buildRun = () => {
            return () => {
                asyncStdoutToPython(`/run/${s.base_endpoint_name}`);
            };
        };


        // The functions that take the core's answers (settingAnswers.ts), as the routes give them to the
        // settings' own (ui_config_setter.ts), here through the store hook's update. A store hook
        // without one takes no answers.
        const answers = settingAnswers(s, (payload, options) => { if (updateValue) updateValue(payload, options); }, updateList);

        result[currentExportName] = current;
        result[updateExportName] = update;
        Object.assign(result, answers);

        if (s.add_endpoint_run_array?.includes("to_backend")) {
            result[runExportName] = buildRun();
        }


        if (s.logics_template_id === "get_list") {
            result[getExportName] = buildGet();
            continue;
        }

        if (s.logics_template_id === "get_only") {
            result[getExportName] = buildGet();
            continue;
        }

        if (s.logics_template_id === "get_set") {
            result[getExportName] = buildGet();
            result[setExportName] = buildSet();
            continue;
        }

        if (s.logics_template_id === "get_set_delete") {
            result[getExportName] = buildGet();
            result[setExportName] = buildSet();
            result[deleteExportName] = buildDelete();
            continue;
        }

        if (s.logics_template_id === "toggle_enable_disable") {
            result[getExportName] = buildGet();
            result[toggleExportName] = () => {
                pending();
                // A switch whose answer is an object says whether it is on by `enabled`
                // (SteamVrAutoLaunch).
                const data = isRecord(current) ? current.data : undefined;
                const isOn = isRecord(data) ? data.enabled === true : data;
                if (isOn) {
                    asyncStdoutToPython(`/set/disable/${s.base_endpoint_name}`);
                } else {
                    asyncStdoutToPython(`/set/enable/${s.base_endpoint_name}`);
                }
            };
            continue;
        }

        if (s.logics_template_id === "weight_download_status") {
            result[`download${base}`] = (weight_type: unknown) => {
                asyncStdoutToPython(`/run/download_${s.base_endpoint_name}`, weight_type);
            };

            continue;
        }
    }

    return { settings: result };
};


export const useConfigFunctions = (Category: string): ConfigFunctions => {
    const { asyncStdoutToPython } = useStdoutToPython();

    switch (Category) {
        case "Vr":
            return {
                sendTextToOverlay: (text: string) => {
                    asyncStdoutToPython("/run/send_text_overlay", text);
                },
            };
        default:
            return {};
    }
};


export type SliderSetterTiming = "on_change" | "on_change_committed";

// One mark under a slider; label is "" where none is shown.
export interface SliderMark {
    value: number;
    label: string;
}

export interface SliderLogicOptions {
    variable: number;
    state?: string;
    // false, or a promise of false, when the value was not sent: the slider goes back.
    setterFunction: (value: number) => unknown;
    postUpdateAction?: () => void;
    min: number;
    max: number;
    step?: number;
    show_label_values?: readonly number[] | null;
    marks_step?: number;
    setter_timing?: SliderSetterTiming;
    debounce_ms?: number;
}

export const useSliderLogic = ({
    variable,
    state,
    setterFunction,
    postUpdateAction,
    min,
    max,
    show_label_values = null,
    marks_step,
    setter_timing = "on_change_committed",
    debounce_ms = 200,
}: SliderLogicOptions) => {
    const [ui_value, setUiValue] = useState(variable);
    const debounceTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

    const debouncedSetter = useCallback((value: number) => {
        if (debounceTimerRef.current) {
            clearTimeout(debounceTimerRef.current);
        }
        if (debounce_ms === 0) return setterFunction(value);
        debounceTimerRef.current = setTimeout(() => {
            Promise.resolve(setterFunction(value)).then(sent => { if (sent === false) setUiValue(variable); });
            debounceTimerRef.current = null;
        }, debounce_ms);
    }, [setterFunction, variable, debounce_ms]);

    useEffect(() => {
        return () => {
            if (debounceTimerRef.current) {
                clearTimeout(debounceTimerRef.current);
            }
        };
    }, []);

    const marks = useMemo(() => {
        if (show_label_values === null && marks_step === undefined) {
            return null;
        }

        const markMap = new Map<number, SliderMark>();

        // 1. marks_step が明示的に指定されている場合、min から max まで marks_step 刻みで目盛りを生成
        if (marks_step !== undefined && marks_step > 0) {
            const decimalPlaces = marks_step.toString().includes('.')
                ? marks_step.toString().split('.')[1].length
                : 0;

            let current = min;
            for (let i = 0; i <= 1000; i++) {
                if (current > max + (marks_step / 10)) break;
                const fixedValue = parseFloat(current.toFixed(decimalPlaces));
                const hasLabel = show_label_values?.includes(fixedValue);
                markMap.set(fixedValue, {
                    value: fixedValue,
                    label: hasLabel ? `${fixedValue}` : "",
                });
                current += marks_step;
            }
        }

        // 2. show_label_values が指定されている場合、その値は必ず mark として含める（label付き）
        if (show_label_values && Array.isArray(show_label_values)) {
            for (const val of show_label_values) {
                if (val >= min && val <= max) {
                    markMap.set(val, {
                        value: val,
                        label: `${val}`,
                    });
                }
            }
        }

        return Array.from(markMap.values()).sort((a, b) => a.value - b.value);
    }, [min, max, marks_step, show_label_values]);

    // setter_timing の値によってuseCallbackの呼び出し数が変わるとHooksルール違反になるため、
    // 常に同数のuseCallbackを呼び出し、公開する関数だけをsetter_timingで切り替える
    const onChangeForOnChange = useCallback((value: number) => {
        setUiValue(value);
        debouncedSetter(value);
    }, [debouncedSetter]);

    const onChangeForCommitted = useCallback((value: number) => {
        setUiValue(value);
    }, []);

    const onChangeCommittedForCommitted = useCallback((value: number) => {
        Promise.resolve(setterFunction(value)).then(sent => { if (sent === false) setUiValue(variable); });
    }, [setterFunction, variable]);

    let onChangeFunction: ((value: number) => void) | undefined;
    let onChangeCommittedFunction: ((value: number) => void) | null | undefined;

    if (setter_timing === "on_change") {
        onChangeFunction = onChangeForOnChange;
        onChangeCommittedFunction = null;
    } else if (setter_timing === "on_change_committed") {
        onChangeFunction = onChangeForCommitted;
        onChangeCommittedFunction = onChangeCommittedForCommitted;
    } else {
        console.error(`Invalid 'setter_timing' value provided to useSliderLogic. Expected 'on_change' or 'on_change_committed'. Received: ${String(setter_timing)}`);
    }

    useEffect(() => {
        if (state === "pending") return;
        if (variable !== ui_value) {
            setUiValue(variable);
        }
        if (postUpdateAction) {
            postUpdateAction();
        }
    }, [variable, state]);

    return {
        ui_value,
        onChangeFunction,
        onChangeCommittedFunction,
        marks,
    };
};


// A text field that saves by itself (#1111): on Enter, or when focus leaves the field, a changed
// value that passes `validate` is sent. Escape puts the saved value back (`revert`). No "saved"
// notice is shown; a refusal is said under the field (`error`).
// `V` is the setting's value; the field holds it, or the text typed into it.
export interface SaveButtonLogicOptions<V = unknown> {
    // The saved value; after a save, the value the backend answered with.
    variable: V;
    state?: string;
    // The write, given INLINE: the field says a refusal of its save under it, so the receive routes
    // raise no notice for it as well (#1111, #1328). A function of its own passes `write` on to
    // the setting's setter.
    setFunction: (value: V | string, write: WriteOptions) => Promise<StdoutResult> | StdoutResult;
    // Saves an empty field by deleting the value (credentials).
    deleteFunction?: (value: undefined, write: WriteOptions) => Promise<StdoutResult> | StdoutResult;
    // What is wrong with a value and what kind of value would do, said beside the field; null when
    // the value may be saved. A value it refuses is never sent.
    validate?: (value: string) => string | null;
    // An API key or another credential (#1111, decided 2): leaving the field empty keeps the
    // saved value and puts it back; only Enter on the empty field deletes it (or clears it).
    // Taken as true when the field has a deleteFunction.
    credential?: boolean;
}

// The value the backend answered a save with, which the field then shows: of the setting's type,
// as the saved value is. Like the atoms' values it is declared here, not checked.
function answeredValue<V>(result: unknown): V;
function answeredValue(result: unknown): unknown {
    return result;
}

export const useSaveButtonLogic = <V>({
    variable,
    state,
    setFunction,
    deleteFunction,
    validate,
    credential = typeof deleteFunction === "function",
}: SaveButtonLogicOptions<V>) => {
    const { t } = useI18n();
    const [input_value, setInputValue] = useState<V | string>(variable);
    // The field's own save (saveMachine.ts): its phase, the save that waits and why one failed.
    const { machine, tracker } = useSaveMachine<V | string>();
    // A value the check refused, said under the field (#1111); it is never sent.
    const [invalid, setInvalid] = useState<string | null>(null);
    const previous = useRef<V | string>(variable);
    const same = (a: unknown, b: unknown) => String(a ?? "") === String(b ?? "");

    const onChangeFunction = (value: V | string) => {
        setInputValue(value);
        tracker.edited();
        setInvalid(null);
    };
    // Sent by commit, which checks first that no save waits.
    const saveFunction = async (): Promise<StdoutResult | undefined> => {
        const value = input_value;
        const id = tracker.sent(value);
        // Whether this save's answer is still taken: an older save's, or one put back, is not.
        const answering = () => tracker.get().request?.id === id || tracker.get().late?.id === id;
        const empty = value === "" || value === null;
        const deleting = empty && typeof deleteFunction === "function";
        try {
            // The field's own save waits for its answer and says its refusal under the field.
            const response = await (deleting ? deleteFunction(undefined, INLINE) : setFunction(empty ? "" : value, INLINE));
            const reply = typeof response === "object" ? response : null;
            if (!answering()) return response;
            if (reply?.status === 200) {
                const answered = answeredValue<V>(reply.result);
                setInputValue(shown => same(shown, value) ? answered : shown);
                previous.current = answered;
                tracker.answered(id, true);
            } else if (response === false || reply?.status) {
                tracker.answered(id, false, reply?.result);
            }
            return response;
        } catch {
            tracker.unsent(id);
            return false;
        }
    };
    // Enter, or focus leaving the field: a changed value is checked and then saved; an unchanged
    // one has nothing to save.
    const commit = async (): Promise<StdoutResult | undefined> => {
        if (tracker.get().request || state === "pending") return;
        if (same(input_value, variable)) {
            tracker.unchanged();
            setInvalid(null);
            return;
        }
        const refused = validate?.(String(input_value ?? "")) ?? null;
        setInvalid(refused);
        if (refused) return;
        return saveFunction();
    };
    // Focus leaving the field: as Enter, except that an emptied credential is put back, not deleted.
    const leave = async (): Promise<StdoutResult | undefined> => {
        if (credential && String(input_value ?? "") === "") {
            discard();
            return;
        }
        return commit();
    };

    useEffect(() => {
        // Pending recovery and rejected responses carry the old confirmed value.
        // Only untouched fields follow a refresh; a save that waits awaits its own answer. A save
        // not answered in time waits no longer: the field follows a refresh again.
        const old = previous.current;
        if (!tracker.get().request) setInputValue(value => same(value, old) ? variable : value);
        previous.current = variable;
    }, [variable]);

    const discard = () => {
        tracker.reset();
        setInputValue(variable);
        setInvalid(null);
    };
    // Enter calls `saveFunction` and leaving the field `leaveFunction`, which check first (commit),
    // and Escape calls `revert`. `error` is what to say under the field.
    // `saveState` is the field's own save: "saving" while it waits, "save_failed" when refused,
    // not sent or not answered in time.
    return { variable: input_value, onChangeFunction, saveFunction: commit, leaveFunction: leave, revert: discard,
        error: invalid ?? saveFailureText(t, machine.failure), saveState: machine.phase };
};
