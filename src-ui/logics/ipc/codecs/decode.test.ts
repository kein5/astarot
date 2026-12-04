import assert from "node:assert/strict";
import { test } from "vitest";
import { anything, boolean, codec, count, like, listOf, mapOf, nullable, number, numbers, object, oneOf, optional, string } from "./decode.ts";

test("a value of the shape comes back as it is", () => {
    const value = { name: "a", count: 2, on: false, items: ["x"], extra: { kept: true } };
    const decoded = codec(object({ name: string, count: number, on: boolean, items: listOf(string) })).decode(value);
    assert.deepEqual(decoded, { ok: true, value });
    assert.equal(decoded.ok && decoded.value, value, "the same object, not a copy");
});

test("a value of another shape says where, and never what the value was", () => {
    const check = codec(object({ profiles: object({ asr: object({ model: string }) }), keys: listOf(string) }));
    assert.deepEqual(check.decode({ profiles: { asr: { model: 7 } }, keys: [] }), { ok: false, error: "answer.profiles.asr.model is not a string" });
    assert.deepEqual(check.decode({ profiles: { asr: { model: "m" } }, keys: ["a", "secret-key-1234"] }), { ok: true,
        value: { profiles: { asr: { model: "m" } }, keys: ["a", "secret-key-1234"] } });
    const refused = check.decode({ profiles: { asr: { model: "m" } }, keys: ["a", { secret: "secret-key-1234" }] });
    assert.deepEqual(refused, { ok: false, error: "answer.keys[1] is not a string" });
    assert.doesNotMatch(JSON.stringify(refused), /secret-key/);
});

test("each check holds its own kind of value", () => {
    const fails = (check: Parameters<typeof codec>[0], value: unknown) => !codec(check).decode(value).ok;
    assert.equal(fails(string, 1), true);
    assert.equal(fails(boolean, "true"), true);
    assert.equal(fails(number, Number.NaN), true);
    assert.equal(fails(number, Number.POSITIVE_INFINITY), true);
    assert.equal(fails(number, "1"), true);
    assert.equal(fails(listOf(number), { 0: 1 }), true);
    assert.equal(fails(object({}), []), true);
    assert.equal(fails(object({}), null), true);
    assert.equal(fails(mapOf(string), { a: "x", b: 1 }), true);
    assert.equal(fails(mapOf(string), ["x"]), true);
    assert.equal(fails(nullable(string), null), false);
    assert.equal(fails(nullable(string), undefined), true);
    assert.equal(fails(optional(string), undefined), false);
    assert.equal(fails(optional(string), null), true);
    assert.equal(fails(anything, undefined), false);
    assert.equal(fails(object({ a: optional(number) }), {}), false);
});

test("each check says what the value should have been", () => {
    const error = (check: Parameters<typeof codec>[0], value: unknown) => { const decoded = codec(check).decode(value); return decoded.ok ? null : decoded.error; };
    assert.deepEqual([error(string, 1), error(boolean, 1), error(number, "1"), error(listOf(string), {}), error(object({}), []), error(mapOf(string), [])], [
        "answer is not a string", "answer is not true or false", "answer is not a number", "answer is not a list",
        "answer is not an object", "answer is not an object"]);
    assert.equal(error(mapOf(number), { a: 1, b: "2" }), "answer.b is not a number");
});

test("a count, a word of a list and a few numbers", () => {
    const error = (check: Parameters<typeof codec>[0], value: unknown) => { const decoded = codec(check).decode(value); return decoded.ok ? null : decoded.error; };
    assert.deepEqual([0, 3, Number.MAX_SAFE_INTEGER].map(value => error(count, value)), [null, null, null]);
    assert.deepEqual([-1, 0.5, "1", Number.MAX_SAFE_INTEGER + 1].map(value => error(count, value)), Array(4).fill("answer is not a count"));
    const word = oneOf(["a", "b"], "a letter");
    assert.deepEqual([error(word, "a"), error(word, "c"), error(word, 1)], [null, "answer is not a letter", "answer is not a letter"]);
    assert.deepEqual([error(numbers(2), [1, 2]), error(numbers(2), [1]), error(numbers(2), [1, 2, 3]), error(numbers(2), [1, "2"]), error(numbers(2), {})],
        [null, "answer is not 2 numbers", "answer is not 2 numbers", "answer[1] is not a number", "answer is not 2 numbers"]);
});

test("a check of a window's message names the message where it differs", () => {
    assert.deepEqual(codec(object({ x: number }), "pointer").decode({ x: "1" }), { ok: false, error: "pointer.x is not a number" });
});

// A setting's value is held to its default's kinds (codecs/settings.ts, initializationFields.ts).
test("a value like a default has each of its fields, each of the default's kind", () => {
    const error = (fallback: unknown, value: unknown) => { const decoded = codec(like(fallback)).decode(value); return decoded.ok ? null : decoded.error; };
    const fallback = { on: false, name: "", size: 1, items: [], place: { x: 0 }, extra: null };
    assert.equal(error(fallback, { on: true, name: "a", size: 2.5, items: [1], place: { x: 3, y: 4 }, extra: { any: 1 }, more: "kept" }), null);
    assert.equal(error(fallback, { on: true, name: "a", size: 2, items: [], place: { x: 3 }, extra: null }), null);
    assert.deepEqual([
        error(fallback, { ...fallback, on: "true" }), error(fallback, { ...fallback, name: 1 }), error(fallback, { ...fallback, size: "1" }),
        error(fallback, { ...fallback, items: {} }), error(fallback, { ...fallback, place: { x: null } }), error(fallback, { ...fallback, extra: [] }),
        error(fallback, []), error(null, "a"), error(undefined, 1),
    ], ["answer.on is not a boolean", "answer.name is not a string", "answer.size is not a number", "answer.items is not a list",
        "answer.place.x is not a number", "answer.extra is not an object or null", "answer is not an object", "answer is not an object or null",
        "answer is not an object or null"]);
    assert.deepEqual([error(null, null), error(undefined, {}), error([], [1]), error(1n, 2n), error(1n, 2)], [null, null, null, null, "answer is not a bigint"]);
});
