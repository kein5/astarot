// A tiny VRM 1.0 made here, so the avatar's window can be tested without anyone's model (#977):
// a box for the body and a box for the head, which carries an embedded PNG face and two morph
// targets bound to the `happy` and `aa` expressions, on the required humanoid bones.

const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
});
const crc32 = (bytes: Uint8Array) => {
    let c = 0xffffffff;
    for (const byte of bytes) c = crcTable[(c ^ byte) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
};
const adler32 = (bytes: Uint8Array) => {
    let a = 1, b = 0;
    for (const byte of bytes) { a = (a + byte) % 65521; b = (b + a) % 65521; }
    return ((b << 16) | a) >>> 0;
};
const u32 = (value: number) => [(value >>> 24) & 0xff, (value >>> 16) & 0xff, (value >>> 8) & 0xff, value & 0xff];
const concat = (parts: (Uint8Array | number[])[]) => {
    const out = new Uint8Array(parts.reduce((total, part) => total + part.length, 0));
    let at = 0;
    for (const part of parts) { out.set(part, at); at += part.length; }
    return out;
};

// A PNG of uncompressed (stored) deflate blocks: no compressor is needed.
const png = (width: number, height: number, rgba: (x: number, y: number) => number[]) => {
    const raw: number[] = [];
    for (let y = 0; y < height; y++) { raw.push(0); for (let x = 0; x < width; x++) raw.push(...rgba(x, y)); }
    const data = new Uint8Array(raw);
    const blocks: number[] = [0x78, 0x01];
    for (let at = 0; at < data.length; at += 65535) {
        const part = data.subarray(at, at + 65535);
        const last = at + 65535 >= data.length ? 1 : 0;
        blocks.push(last, part.length & 0xff, part.length >>> 8, ~part.length & 0xff, (~part.length >>> 8) & 0xff, ...part);
    }
    blocks.push(...u32(adler32(data)));
    const chunk = (kind: string, body: Uint8Array | number[]) => {
        const typed = concat([new TextEncoder().encode(kind), body]);
        return concat([u32(body.length), typed, u32(crc32(typed))]);
    };
    return concat([[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a],
        chunk("IHDR", [...u32(width), ...u32(height), 8, 6, 0, 0, 0]), chunk("IDAT", blocks), chunk("IEND", [])]);
};

type Vec = [number, number, number];
// 24 vertices (4 per face, counter-clockwise from outside) with normals and UVs, and 36 indices.
const box = (centre: Vec, size: Vec) => {
    const faces: [Vec, Vec, Vec][] = [[[1, 0, 0], [0, 1, 0], [0, 0, 1]], [[-1, 0, 0], [0, 1, 0], [0, 0, -1]], [[0, 1, 0], [0, 0, 1], [1, 0, 0]],
        [[0, -1, 0], [0, 0, -1], [1, 0, 0]], [[0, 0, 1], [0, 1, 0], [-1, 0, 0]], [[0, 0, -1], [0, 1, 0], [1, 0, 0]]];
    const positions: Vec[] = [], normals: Vec[] = [], uvs: [number, number][] = [], indices: number[] = [];
    for (const [normal, up, right] of faces) {
        const base = positions.length;
        for (const [u, v] of [[-1, -1], [1, -1], [1, 1], [-1, 1]]) {
            positions.push([0, 1, 2].map(i => centre[i] + (normal[i] + right[i] * u + up[i] * v) * size[i] / 2) as Vec);
            normals.push(normal);
            uvs.push([(u + 1) / 2, (1 - v) / 2]);
        }
        indices.push(base, base + 2, base + 1, base, base + 3, base + 2);
    }
    return { positions, normals, uvs, indices };
};

export const testVrm = (): ArrayBuffer => {
    const chunks: Uint8Array[] = [];
    let length = 0;
    const views: object[] = [], accessors: object[] = [];
    const add = (bytes: Uint8Array, target?: number) => {
        const pad = (4 - (length % 4)) % 4;
        if (pad) { chunks.push(new Uint8Array(pad)); length += pad; }
        views.push({ buffer: 0, byteOffset: length, byteLength: bytes.length, ...(target ? { target } : {}) });
        chunks.push(bytes); length += bytes.length;
        return views.length - 1;
    };
    const floats = (values: number[][], type: string, bounds = false) => {
        const view = add(new Uint8Array(new Float32Array(values.flat()).buffer), 34962);
        accessors.push({ bufferView: view, componentType: 5126, count: values.length, type,
            ...(bounds ? { min: [0, 1, 2].map(i => Math.min(...values.map(v => v[i]))), max: [0, 1, 2].map(i => Math.max(...values.map(v => v[i]))) } : {}) });
        return accessors.length - 1;
    };
    const shorts = (values: number[]) => {
        const view = add(new Uint8Array(new Uint16Array(values).buffer), 34963);
        accessors.push({ bufferView: view, componentType: 5123, count: values.length, type: "SCALAR" });
        return accessors.length - 1;
    };
    const head = box([0, 0.13, 0], [0.22, 0.26, 0.22]);
    const body = box([0, -0.05, 0], [0.36, 0.5, 0.2]);
    const face = png(64, 64, (x, y) => (y >= 18 && y <= 24 && ((x >= 14 && x <= 20) || (x >= 43 && x <= 49))) || (y >= 44 && y <= 47 && x >= 24 && x <= 40)
        ? [40, 30, 60, 255] : [250, 214, 190, 255]);
    const meshes = [
        { primitives: [{ attributes: { POSITION: floats(head.positions, "VEC3", true), NORMAL: floats(head.normals, "VEC3"), TEXCOORD_0: floats(head.uvs, "VEC2") },
            indices: shorts(head.indices), material: 0,
            targets: [{ POSITION: floats(head.positions.map(p => [p[0] * 0.12, 0, 0]), "VEC3", true) },
                { POSITION: floats(head.positions.map(p => [0, (p[1] - 0.13) * 0.3, 0]), "VEC3", true) }] }], weights: [0, 0] },
        { primitives: [{ attributes: { POSITION: floats(body.positions, "VEC3", true), NORMAL: floats(body.normals, "VEC3"), TEXCOORD_0: floats(body.uvs, "VEC2") },
            indices: shorts(body.indices), material: 1 }] },
    ];
    const image = add(face);
    const bones: [string, string | null, Vec][] = [["hips", null, [0, 0.95, 0]], ["spine", "hips", [0, 0.1, 0]], ["chest", "spine", [0, 0.15, 0]],
        ["neck", "chest", [0, 0.2, 0]], ["head", "neck", [0, 0.1, 0]],
        ["leftUpperLeg", "hips", [0.1, -0.05, 0]], ["leftLowerLeg", "leftUpperLeg", [0, -0.4, 0]], ["leftFoot", "leftLowerLeg", [0, -0.4, 0]],
        ["rightUpperLeg", "hips", [-0.1, -0.05, 0]], ["rightLowerLeg", "rightUpperLeg", [0, -0.4, 0]], ["rightFoot", "rightLowerLeg", [0, -0.4, 0]],
        ["leftUpperArm", "chest", [0.2, 0.15, 0]], ["leftLowerArm", "leftUpperArm", [0.25, 0, 0]], ["leftHand", "leftLowerArm", [0.25, 0, 0]],
        ["rightUpperArm", "chest", [-0.2, 0.15, 0]], ["rightLowerArm", "rightUpperArm", [-0.25, 0, 0]], ["rightHand", "rightLowerArm", [-0.25, 0, 0]]];
    const nodes: { name: string; mesh?: number; translation?: Vec; children?: number[] }[] = [{ name: "Head mesh", mesh: 0 }, { name: "Body mesh", mesh: 1 }];
    const index: Record<string, number> = {};
    for (const [name, , offset] of bones) { index[name] = nodes.length; nodes.push({ name, translation: offset }); }
    for (const [name, parent] of bones) if (parent) (nodes[index[parent]].children ??= []).push(index[name]);
    (nodes[index.head].children ??= []).push(0);
    (nodes[index.chest].children ??= []).push(1);
    const json = {
        asset: { version: "2.0", generator: "ASTAROT integration tests" },
        extensionsUsed: ["VRMC_vrm"], scene: 0, scenes: [{ nodes: [index.hips] }], nodes, meshes,
        materials: [{ name: "face", pbrMetallicRoughness: { baseColorTexture: { index: 0 }, metallicFactor: 0, roughnessFactor: 1 } },
            { name: "body", pbrMetallicRoughness: { baseColorFactor: [0.45, 0.3, 0.75, 1], metallicFactor: 0, roughnessFactor: 1 } }],
        textures: [{ source: 0, sampler: 0 }], samplers: [{ magFilter: 9729, minFilter: 9729 }],
        images: [{ bufferView: image, mimeType: "image/png", name: "face" }],
        accessors, bufferViews: views, buffers: [{ byteLength: 0 }],
        extensions: { VRMC_vrm: {
            specVersion: "1.0",
            meta: { name: "Test box", version: "1", authors: ["ASTAROT tests"], licenseUrl: "https://vrm.dev/licenses/1.0/",
                avatarPermission: "everyone", commercialUsage: "personalNonProfit", allowRedistribution: false, modification: "prohibited" },
            humanoid: { humanBones: Object.fromEntries(bones.map(([name]) => [name, { node: index[name] }])) },
            expressions: { preset: { happy: { morphTargetBinds: [{ node: 0, index: 0, weight: 1 }] }, aa: { morphTargetBinds: [{ node: 0, index: 1, weight: 1 }] } } },
            lookAt: { type: "bone", offsetFromHeadBone: [0, 0.06, 0] },
        } },
    };
    const pad = (4 - (length % 4)) % 4;
    if (pad) { chunks.push(new Uint8Array(pad)); length += pad; }
    json.buffers[0].byteLength = length;
    let text = new TextEncoder().encode(JSON.stringify(json));
    text = concat([text, new Array((4 - (text.length % 4)) % 4).fill(0x20)]);
    const le = (value: number) => [value & 0xff, (value >>> 8) & 0xff, (value >>> 16) & 0xff, (value >>> 24) & 0xff];
    const glb = concat([new TextEncoder().encode("glTF"), le(2), le(12 + 8 + text.length + 8 + length),
        le(text.length), new TextEncoder().encode("JSON"), text, le(length), [0x42, 0x49, 0x4e, 0x00], ...chunks]);
    return glb.buffer;
};
