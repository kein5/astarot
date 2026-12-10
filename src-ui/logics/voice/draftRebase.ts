type Fields = Record<string, unknown>;

const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);
const record = (value: unknown): value is Fields => value !== null && typeof value === "object" && !Array.isArray(value);

// Moves unsaved edits onto a newer saved value, e.g. after a model path was
// applied. Fields the user did not edit follow the backend; edited fields keep
// the user's value. Key order follows `saved` so dirty checks stay stable.
// A field the user added or edited stays though the newer saved value leaves it out,
// after the saved value's fields: the core leaves out some fields where they say
// what the others imply (a realtime source's `follow_devices`), so an answer to an
// earlier save has no such field. One the user did not edit goes with the backend.
// (The assertions below follow the `every(record)` check, which does not narrow each value.)
export const rebaseDraft = <T>(base: unknown, draft: T, saved: T): T => {
    if (same(draft, base)) return saved;
    if (![base, draft, saved].every(record)) return draft;
    const [before, edited, after] = [base, draft, saved] as Fields[];
    const added = Object.keys(edited).filter(key => !(key in after) && edited[key] !== undefined && !(key in before && same(edited[key], before[key])));
    return Object.fromEntries([...Object.keys(after).map(key => [key, rebaseDraft(before[key], edited[key], after[key])]),
        ...added.map(key => [key, edited[key]])]) as T;
};
