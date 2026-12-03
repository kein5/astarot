import assert from "node:assert/strict";
import { test } from "vitest";
import { imageSize } from "./scene.ts";

const u32 = (value: number) => [(value >>> 24) & 0xff, (value >>> 16) & 0xff, (value >>> 8) & 0xff, value & 0xff];
const u16 = (value: number) => [(value >>> 8) & 0xff, value & 0xff];

test("a PNG's and a JPEG's size is read from the header, before anything is decoded", () => {
    // #977: an image too large for the avatar is refused without decoding it.
    const png = Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, ...u32(13), 0x49, 0x48, 0x44, 0x52, ...u32(16384), ...u32(512), 8, 6, 0, 0, 0]);
    assert.deepEqual(imageSize(png), { width: 16384, height: 512 });
    // A JPEG with an APP0 segment before its baseline frame (SOF0), and one with a progressive frame (SOF2).
    const app0 = [0xff, 0xe0, ...u16(16), ...Array(14).fill(0)];
    const frame = (marker: number) => [0xff, marker, ...u16(17), 8, ...u16(1080), ...u16(1920), 3, ...Array(9).fill(0)];
    assert.deepEqual(imageSize(Uint8Array.from([0xff, 0xd8, ...app0, ...frame(0xc0)])), { width: 1920, height: 1080 });
    assert.deepEqual(imageSize(Uint8Array.from([0xff, 0xd8, ...frame(0xc2)])), { width: 1920, height: 1080 });
    // Fill bytes before a marker are passed over.
    assert.deepEqual(imageSize(Uint8Array.from([0xff, 0xd8, 0xff, 0xff, 0xff, ...frame(0xc0).slice(1)])), { width: 1920, height: 1080 });
    // A Huffman table (DHT, 0xC4) is not a frame.
    assert.deepEqual(imageSize(Uint8Array.from([0xff, 0xd8, 0xff, 0xc4, ...u16(4), 0, 0, ...frame(0xc0)])), { width: 1920, height: 1080 });
    // Another kind, or a header cut short: not read, and so not decoded.
    for (const bytes of [Uint8Array.from([0x52, 0x49, 0x46, 0x46, 0, 0, 0, 0]), png.subarray(0, 20), Uint8Array.from([0xff, 0xd8, 0xff]), new Uint8Array()]) {
        assert.equal(imageSize(bytes), null);
    }
});
