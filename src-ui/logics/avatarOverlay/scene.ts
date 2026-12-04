// Draws the AI's avatar (#977): the user's VRM file, from the chest up, on a see-through canvas,
// with the face and pose motion.ts gives for each animation frame.
//
// The page's content security policy loads nothing but the app's own files: the model comes as
// bytes from the shell (avatar_overlay_model), and its images are decoded straight from those
// bytes (decodeInlineImages) instead of through blob: URLs, which the policy does not allow.

import {
    AmbientLight, Box3, DirectionalLight, Object3D, PerspectiveCamera, Scene, SRGBColorSpace, Texture, Vector3, WebGLRenderer,
} from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import type { GLTFLoaderPlugin, GLTFParser } from "three/examples/jsm/loaders/GLTFLoader.js";
import { VRMLoaderPlugin, VRMUtils } from "@pixiv/three-vrm";
import type { VRM } from "@pixiv/three-vrm";
import type { ExpressionName, Face } from "./motion.ts";

// Why a model could not be shown, as the main window words it (common_error.window.*).
export type ModelProblem = "avatar_model_not_vrm" | "avatar_model_external_image" | "avatar_model_images_too_large" | "avatar_model_unreadable";

// The largest image a model may carry, each way, and the pixels of all its images together: the
// file's size limit (256 MB) bounds what is read, and these bound what its images take decoded.
export const MAX_IMAGE_SIDE = 8192;
export const MAX_IMAGE_PIXELS = 128 * 1024 * 1024;

export class ModelError extends Error {
    readonly code: ModelProblem;
    constructor(code: ModelProblem) {
        super(code);
        this.code = code;
    }
}

// The size of a PNG or JPEG image from its header, without decoding it; null for another kind or a
// header that cannot be read. glTF's images are PNG or JPEG, and an image whose size cannot be read
// is not decoded.
export const imageSize = (bytes: Uint8Array): { width: number; height: number } | null => {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    if (bytes.length >= 24 && view.getUint32(0) === 0x89504e47 && view.getUint32(12) === 0x49484452) {
        return { width: view.getUint32(16), height: view.getUint32(20) };
    }
    if (bytes.length >= 4 && view.getUint16(0) === 0xffd8) {
        let at = 2;
        while (at + 9 <= bytes.length && bytes[at] === 0xff) {
            // A marker may follow any number of fill bytes (0xFF).
            if (bytes[at + 1] === 0xff) {
                at += 1;
                continue;
            }
            const marker = bytes[at + 1];
            const length = view.getUint16(at + 2);
            // The start-of-frame markers (SOF0 to SOF15, apart from DHT, JPG and DAC) carry the size.
            if (marker >= 0xc0 && marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc) {
                return { width: view.getUint16(at + 7), height: view.getUint16(at + 5) };
            }
            at += 2 + length;
        }
    }
    return null;
};

// Whether an image this large, with the pixels counted so far, goes past the limits.
const tooLarge = (width: number, height: number, pixels: number) =>
    width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE || pixels + width * height > MAX_IMAGE_PIXELS;

// What decoding a model's images found: the bitmaps made, closed when the model goes, and whether
// an image pointed outside the file.
export interface DecodedImages {
    bitmaps: ImageBitmap[];
    external: boolean;
    // An image, or all of them together, was larger than the limits above.
    tooLarge?: boolean;
    // An image's size could not be read from its header (not a PNG or a JPEG).
    unreadable?: boolean;
    pixels?: number;
}

// glTF's images, decoded from the model's own bytes (GLTFParser.loadImageSource would make a blob:
// URL for each). A VRM file is a glTF binary that carries every image; one that points elsewhere
// is refused, as nothing but the file is read. The loader drops a texture it could not load and
// goes on, so the refusal is also noted in `found`, and load() refuses the whole model for it.
export const decodeInlineImages = (parser: GLTFParser, found: DecodedImages = { bitmaps: [], external: false }): GLTFLoaderPlugin => {
    const decoded = new Map<number, Promise<Texture>>();
    const target = parser as GLTFParser & { loadImageSource: (index: number) => Promise<Texture> };
    target.loadImageSource = (index: number) => {
        const known = decoded.get(index);
        if (known) return known.then(texture => texture.clone());
        const source = parser.json.images?.[index] as { bufferView?: number; mimeType?: string } | undefined;
        if (source?.bufferView === undefined) {
            found.external = true;
            return Promise.reject(new ModelError("avatar_model_external_image"));
        }
        const texture = parser.getDependency("bufferView", source.bufferView)
            .then((view: ArrayBuffer) => {
                // Checked from its header, before any of it is decoded, and its pixels kept for it, so
                // images decoded at the same time cannot go past the budget together. One whose size
                // cannot be read is not decoded.
                const size = imageSize(new Uint8Array(view));
                if (!size || size.width === 0 || size.height === 0) {
                    found.unreadable = true;
                    throw new ModelError("avatar_model_unreadable");
                }
                if (tooLarge(size.width, size.height, found.pixels ?? 0)) {
                    found.tooLarge = true;
                    throw new ModelError("avatar_model_images_too_large");
                }
                found.pixels = (found.pixels ?? 0) + size.width * size.height;
                return createImageBitmap(new Blob([view], { type: source.mimeType ?? "image/png" }),
                    { premultiplyAlpha: "none", colorSpaceConversion: "none" });
            })
            .then(bitmap => {
                found.bitmaps.push(bitmap);
                const made = new Texture(bitmap);
                made.needsUpdate = true;
                made.userData.mimeType = source.mimeType;
                return made;
            });
        decoded.set(index, texture);
        return texture;
    };
    return { name: "astarot_inline_images" };
};

// Expressions motion.ts gives that are set on the model; lookUp moves the gaze instead, as a
// model's own look-at may drive that expression itself.
const SET: readonly ExpressionName[] = ["happy", "angry", "sad", "relaxed", "surprised", "aa", "ih", "ou", "ee", "oh", "blink"];
// The camera's field of view, and how much of the avatar (in metres, from the top of the head) it shows.
const FOV = 22;
const SHOWN_HEIGHT = 0.7;
// Above the head bone, the top of the head is this far at least (a model without a mesh up there)
// and at most (a tall hat or ears do not push the face down out of sight).
const HEAD_TOP = { least: 0.15, most: 0.45 };
// Room left above the top of the head.
const HEADROOM = 0.04;

export class AvatarScene {
    private readonly renderer: WebGLRenderer;
    private readonly scene = new Scene();
    private readonly camera = new PerspectiveCamera(FOV, 1, 0.05, 20);
    private readonly gaze = new Object3D();
    private vrm: VRM | null = null;
    // The shown model's decoded images, closed with it.
    private bitmaps: ImageBitmap[] = [];
    private rest = { neck: 0, head: 0 };
    private top = 1.6;

    constructor(canvas: HTMLCanvasElement) {
        this.renderer = new WebGLRenderer({ canvas, alpha: true, antialias: true, premultipliedAlpha: true });
        this.renderer.setClearColor(0x000000, 0);
        this.renderer.outputColorSpace = SRGBColorSpace;
        const light = new DirectionalLight(0xffffff, Math.PI * 0.9);
        light.position.set(0.6, 1.6, 2).normalize();
        this.scene.add(light, new AmbientLight(0xffffff, Math.PI * 0.35), this.gaze);
    }

    resize(width: number, height: number, ratio: number) {
        this.renderer.setPixelRatio(ratio);
        this.renderer.setSize(width, height, false);
        this.camera.aspect = width / Math.max(1, height);
        this.camera.updateProjectionMatrix();
        this.frameCamera();
    }

    // Shows the model in `bytes`, in place of the one shown.
    async load(bytes: ArrayBuffer) {
        const loader = new GLTFLoader();
        const found: DecodedImages = { bitmaps: [], external: false };
        loader.register(parser => decodeInlineImages(parser, found));
        loader.register(parser => new VRMLoaderPlugin(parser));
        let vrm: VRM | undefined;
        let gltfScene: Object3D | undefined;
        const refuse = (problem: ModelProblem) => {
            if (gltfScene) VRMUtils.deepDispose(gltfScene);
            for (const bitmap of found.bitmaps) bitmap.close();
            return new ModelError(problem);
        };
        try {
            const gltf = await loader.parseAsync(bytes, "");
            gltfScene = gltf.scene;
            vrm = gltf.userData.vrm as VRM | undefined;
        } catch (error) {
            throw refuse(error instanceof ModelError ? error.code : "avatar_model_unreadable");
        }
        if (found.external) throw refuse("avatar_model_external_image");
        if (found.tooLarge) throw refuse("avatar_model_images_too_large");
        if (found.unreadable) throw refuse("avatar_model_unreadable");
        if (!vrm?.humanoid) throw refuse("avatar_model_not_vrm");
        this.unload();
        this.bitmaps = found.bitmaps;
        VRMUtils.removeUnnecessaryVertices(vrm.scene);
        VRMUtils.combineSkeletons(vrm.scene);
        VRMUtils.rotateVRM0(vrm);
        vrm.scene.traverse(object => { object.frustumCulled = false; });
        // From the T-pose the model is made in to arms at its sides.
        const arm = (name: "leftUpperArm" | "rightUpperArm", angle: number) => {
            const bone = vrm.humanoid.getNormalizedBoneNode(name);
            if (bone) bone.rotation.z = angle;
        };
        arm("leftUpperArm", -1.2);
        arm("rightUpperArm", 1.2);
        this.rest = {
            neck: vrm.humanoid.getNormalizedBoneNode("neck")?.rotation.x ?? 0,
            head: vrm.humanoid.getNormalizedBoneNode("head")?.rotation.x ?? 0,
        };
        if (vrm.lookAt) {
            vrm.lookAt.target = this.gaze;
            vrm.lookAt.autoUpdate = true;
        }
        this.scene.add(vrm.scene);
        vrm.update(0);
        // The top of the model above the head bone, from its meshes as posed.
        const head = vrm.humanoid.getNormalizedBoneNode("head");
        const headY = head ? head.getWorldPosition(new Vector3()).y : 1.4;
        const box = new Box3().setFromObject(vrm.scene);
        const above = Number.isFinite(box.max.y) ? box.max.y - headY : HEAD_TOP.least;
        this.top = headY + Math.min(HEAD_TOP.most, Math.max(HEAD_TOP.least, above)) + HEADROOM;
        this.vrm = vrm;
        this.frameCamera();
    }

    private frameCamera() {
        // From just above the head down to the chest.
        const centre = this.top - SHOWN_HEIGHT / 2;
        const distance = SHOWN_HEIGHT / 2 / Math.tan((FOV * Math.PI) / 360) / Math.min(1, this.camera.aspect * 1.4);
        this.camera.position.set(0, centre, distance);
        this.camera.lookAt(0, centre, 0);
    }

    unload() {
        if (!this.vrm) return;
        this.scene.remove(this.vrm.scene);
        VRMUtils.deepDispose(this.vrm.scene);
        // The textures are gone; their bitmaps go now rather than when they are collected.
        for (const bitmap of this.bitmaps) bitmap.close();
        this.bitmaps = [];
        this.vrm = null;
    }

    // Puts the face on the model and draws it. `delta`: seconds since the last frame.
    render(face: Face, delta: number) {
        const vrm = this.vrm;
        if (vrm) {
            for (const name of SET) vrm.expressionManager?.setValue(name, face.expressions[name]);
            const head = vrm.humanoid.getNormalizedBoneNode("head");
            const neck = vrm.humanoid.getNormalizedBoneNode("neck");
            // The neck takes a third of the head's turn, so it bends along it.
            if (neck) neck.rotation.set(this.rest.neck + face.head.pitch / 3, face.head.yaw / 3, face.head.roll / 3);
            if (head) head.rotation.set(this.rest.head + (face.head.pitch * 2) / 3, (face.head.yaw * 2) / 3, (face.head.roll * 2) / 3);
            const chest = vrm.humanoid.getNormalizedBoneNode("chest") ?? vrm.humanoid.getNormalizedBoneNode("spine");
            if (chest) chest.rotation.x = face.chest.pitch;
            // The eyes look at the viewer, and up and aside while the avatar thinks.
            const up = face.expressions.lookUp;
            this.gaze.position.set(this.camera.position.x + up * 0.6, this.camera.position.y + up * 0.5, this.camera.position.z);
            vrm.update(delta);
        }
        this.renderer.render(this.scene, this.camera);
    }

    dispose() {
        this.unload();
        this.renderer.dispose();
    }
}
