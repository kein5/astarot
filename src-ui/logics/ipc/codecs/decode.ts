// The checks the core's answers and the windows' messages go through at the UI's boundary (#1334):
// small hand-written decoders (decided as ★7 (a)) whose shapes the contract test holds against the
// core's own answers (core_payloads.json, written by native/core/tests/ui_payloads.rs).
//
// A check says where a value does not have its shape and what it should have been, or null when
// it fits. It never says the value: an answer can hold a key or a path.

export type Check = (value: unknown, at: string) => string | null;

export type Decoded<T> = { ok: true; value: T } | { ok: false; error: string };

export interface Codec<T> {
    // The value as T once it has the shape; the place it does not, otherwise.
    decode(value: unknown): Decoded<T>;
}

type Fields = { readonly [key: string]: unknown };

export const isRecord = (value: unknown): value is Fields => typeof value === "object" && value !== null && !Array.isArray(value);

// The one place a checked value becomes its type: the check has just held it to that shape. The
// place a refusal names starts at root: "answer" for the core's answers, "message" for a window's.
export const codec = <T>(check: Check, root = "answer"): Codec<T> => ({
    decode: value => {
        const error = check(value, root);
        return error === null ? { ok: true, value: value as T } : { ok: false, error };
    },
});

export const anything: Check = () => null;
export const string: Check = (value, at) => typeof value === "string" ? null : `${at} is not a string`;
export const boolean: Check = (value, at) => typeof value === "boolean" ? null : `${at} is not true or false`;
// Number.isFinite takes only a number: a string of digits is not one.
export const number: Check = (value, at) => Number.isFinite(value) ? null : `${at} is not a number`;

// A whole number from 0, such as a count or a place in a list.
export const count: Check = (value, at) => typeof value === "number" && Number.isSafeInteger(value) && value >= 0 ? null : `${at} is not a count`;
// One of a fixed list of words.
export const oneOf = (words: readonly string[], what: string): Check => (value, at) =>
    typeof value === "string" && words.includes(value) ? null : `${at} is not ${what}`;

export const nullable = (check: Check): Check => (value, at) => value === null ? null : check(value, at);
export const optional = (check: Check): Check => (value, at) => value === undefined ? null : check(value, at);

export const listOf = (check: Check): Check => (value, at) => {
    if (!Array.isArray(value)) return `${at} is not a list`;
    for (const [index, item] of value.entries()) {
        const error = check(item, `${at}[${index}]`);
        if (error !== null) return error;
    }
    return null;
};

// A list of exactly so many numbers, such as a size or a rectangle.
export const numbers = (length: number): Check => (value, at) =>
    Array.isArray(value) && value.length === length ? listOf(number)(value, at) : `${at} is not ${length} numbers`;

// An object with at least these fields; others pass, as an older or newer core may send more.
export const object = (fields: Readonly<Record<string, Check>>): Check => (value, at) => {
    if (!isRecord(value)) return `${at} is not an object`;
    for (const [key, check] of Object.entries(fields)) {
        const error = check(value[key], `${at}.${key}`);
        if (error !== null) return error;
    }
    return null;
};

// An object whose every field has one shape.
export const mapOf = (check: Check): Check => (value, at) => {
    if (!isRecord(value)) return `${at} is not an object`;
    for (const [key, item] of Object.entries(value)) {
        const error = check(item, `${at}.${key}`);
        if (error !== null) return error;
    }
    return null;
};

// A value of the kind of a fallback, as a setting's value is held to its default
// (codecs/settings.ts, initializationFields.ts): an object with each of the fallback's fields, each
// of its kind (others pass), a list, a number, or a value of the same type. A fallback of null or
// nothing takes an object or null.
export const like = (fallback: unknown): Check => {
    if (fallback === null || fallback === undefined) return (value, at) => value === null || isRecord(value) ? null : `${at} is not an object or null`;
    if (Array.isArray(fallback)) return (value, at) => Array.isArray(value) ? null : `${at} is not a list`;
    if (isRecord(fallback)) return object(Object.fromEntries(Object.entries(fallback).map(([key, item]) => [key, like(item)])));
    if (typeof fallback === "number") return number;
    return (value, at) => typeof value === typeof fallback ? null : `${at} is not a ${typeof fallback}`;
};
