export const LANGUAGE_MUTATION_ENDPOINTS = [
    "/set/data/selected_tab_no",
    "/set/data/selected_your_languages",
    "/set/data/selected_target_languages",
    "/set/data/selected_translation_engines",
    "/run/swap_your_language_and_target_language",
] as const;

export type LanguageMutationEndpoint = (typeof LANGUAGE_MUTATION_ENDPOINTS)[number];

// A language write from the main window ("pc") or the VR panel ("vr").
export interface LanguageMutationRequest {
    requestId: string;
    source: string;
    endpoint: string;
    expectedSnapshot?: unknown;
}

// A request to one of the language writes, as one is begun (ipcClient.ts names it so).
export type LanguageMutationWrite = LanguageMutationRequest & { endpoint: LanguageMutationEndpoint };

export type LanguageMutationInFlight = LanguageMutationWrite & { kind: "saving" | "unconfirmed" };

export interface LanguageMutationOutcome {
    reason?: string;
    status?: number;
}

export interface LanguageMutationResult extends LanguageMutationOutcome {
    requestId: string;
    endpoint: string;
    kind: "rejected" | "success" | "failure" | "unconfirmed";
}

export interface LanguageMutationState {
    inFlight: LanguageMutationInFlight | null;
    lastVrResult: LanguageMutationResult | null;
}

export interface LanguageMutationResponse {
    endpoint: string;
    status: number;
    // The request_id the write carried, which the core repeats (#1327): the write's requestId.
    request_id?: unknown;
}

export interface LanguageMutationCoordinator {
    getState: () => LanguageMutationState;
    reject: (request: LanguageMutationRequest, reason: string) => void;
    begin: (request: LanguageMutationWrite, snapshot: unknown) => boolean;
    complete: (response: LanguageMutationResponse) => LanguageMutationInFlight | null;
    failBeforeSend: (requestId: string, reason: string) => LanguageMutationInFlight | null;
    markUnconfirmed: (requestId: string, reason: string) => boolean;
    reset: () => void;
}

export const isLanguageMutation = (endpoint: string): endpoint is LanguageMutationEndpoint =>
    (LANGUAGE_MUTATION_ENDPOINTS as readonly string[]).includes(endpoint);

// キーの順に左右されない文字列にする。VR画面からの要求は Tauri の emit を通るとキーが辞書順に並び替わる
// (serde_json の Value は順序を保たない) ため、JSON.stringify の素の比較では内容が同じでも食い違う
const canonical = (value: unknown): string => JSON.stringify(value, (_key: string, v: unknown): unknown =>
    v && typeof v === "object" && !Array.isArray(v)
        ? Object.fromEntries(Object.keys(v).sort().map(key => [key, (v as Record<string, unknown>)[key]]))
        : v);
export const sameSnapshot = (a: unknown, b: unknown): boolean => canonical(a) === canonical(b);

// A success or an error ends a write; a log line (348) or anything else below 400 does not.
const isFinalStatus = (status: unknown) => typeof status === "number" && (status === 200 || (status >= 400 && status < 600));

// The answer to this write: the core repeats the write's requestId as request_id (#1327), so the
// answer to another window's write to the same endpoint is not taken for it. A line without one
// is matched by its endpoint, as before.
export const answersLanguageWrite = (request: LanguageMutationRequest, response: LanguageMutationResponse): boolean =>
    response.endpoint === request.endpoint && (typeof response.request_id !== "string" || response.request_id === request.requestId);

// Admit only one language write across PC and VR, and retain its ownership until its final
// response, even after a timeout: the settings it read before it was sent stay as they were while
// it runs.
export function createLanguageMutationCoordinator(
    publish: (state: LanguageMutationState) => void,
    onReject: (request: LanguageMutationRequest, reason: string) => void = () => {},
): LanguageMutationCoordinator {
    let state: LanguageMutationState = { inFlight: null, lastVrResult: null };
    const result = (request: LanguageMutationRequest, kind: LanguageMutationResult["kind"], extra: LanguageMutationOutcome = {}) => {
        if (request.source === "vr") {
            state = { ...state, lastVrResult: { requestId: request.requestId, endpoint: request.endpoint, kind, ...extra } };
        }
        publish(state);
    };
    return {
        getState: () => state,
        reject(request, reason) {
            // 実機で「言語を変えられなかった」原因を後から追えるよう、メイン画面のコンソールに理由を残す
            console.warn("[language] rejected", reason, request.endpoint, request.source);
            result(request, "rejected", { reason }); onReject(request, reason);
        },
        begin(request, snapshot) {
            if (state.inFlight) { this.reject(request, "busy"); return false; }
            if (!sameSnapshot(request.expectedSnapshot, snapshot)) {
                this.reject(request, "stale"); return false;
            }
            state = { ...state, inFlight: { ...request, kind: "saving" } };
            publish(state);
            return true;
        },
        complete(response) {
            const request = state.inFlight;
            // Every error answers the write, not only the listed ones: a 403 (a relay refused
            // by the VR panel's list) or 409 must not keep the write in flight forever.
            if (!request || !answersLanguageWrite(request, response) || !isFinalStatus(response.status)) return null;
            state = { ...state, inFlight: null };
            if (response.status !== 200) console.warn("[language] failed", response.status, response.endpoint);
            result(request, response.status === 200 ? "success" : "failure", { status: response.status });
            return request;
        },
        failBeforeSend(requestId, reason) {
            const request = state.inFlight;
            if (!request || request.requestId !== requestId) return null;
            state = { ...state, inFlight: null };
            console.warn("[language] failed before send", reason, request.endpoint);
            result(request, "failure", { reason });
            return request;
        },
        markUnconfirmed(requestId, reason) {
            const request = state.inFlight;
            if (!request || request.requestId !== requestId) return false;
            state = { ...state, inFlight: { ...request, kind: "unconfirmed" } };
            result(request, "unconfirmed", { reason });
            return true;
        },
        reset() {
            const request = state.inFlight;
            state = { ...state, inFlight: null };
            if (request) result(request, "failure", { reason: "backend-restarted" });
            else publish(state);
        },
    };
}
