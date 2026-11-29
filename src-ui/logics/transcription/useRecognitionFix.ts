import { createDomainStore } from "../state/createDomainStore.ts";
import type { RecognitionFix } from "./recognitionFix";

// A model download started from the fix (#1225): the switch it fixes, the catalog id, the job id
// the state showed before it was started (an earlier job is not this one), and the recognition
// model path saved when it started, which the apply expects and whose change says it was applied.
export interface RecognitionFixWait {
    fix: RecognitionFix;
    model: string;
    before: string | null;
    expected: string;
}

// Main-window only. A refused Mic transcription or Listening switch opens the fix; a newer refusal
// replaces the one shown. The wait for a download outlives the dialog.
interface RecognitionFixState {
    request: RecognitionFix | null;
    waiting: RecognitionFixWait | null;
}
const fixes = createDomainStore<RecognitionFixState>("recognitionFix", { request: null, waiting: null });

export const useRecognitionFix = () => {
    const request = fixes.useValue("request"), waiting = fixes.useValue("waiting");
    const { request: setRequest, waiting: setWaiting } = fixes.setters;
    const open = (fix: RecognitionFix) => setRequest(fix);
    return { request, open, setRequest, waiting, setWaiting };
};
