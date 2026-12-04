// The avatar's window at work (#977): reads the cues and the model the main window handed to the
// shell, moves the avatar with them (motion.ts) and draws it each animation frame. Apart from the
// page's component, so that a test can run it with a fake drawing, clock and window.

import type { AvatarOverlayBridge, AvatarSnapshot } from "./bridge.ts";
import { readCue } from "./cues.ts";
import { AvatarMotion } from "./motion.ts";
import type { Face } from "./motion.ts";

// What draws the avatar: scene.ts with three.js in the app.
export interface AvatarDrawing {
    load: (bytes: ArrayBuffer) => Promise<void>;
    unload: () => void;
    resize: (width: number, height: number, ratio: number) => void;
    render: (face: Face, delta: number) => void;
    dispose: () => void;
}

// What the page gives it: the shell, the drawing, the clock, the animation frames and the window's size.
export interface AvatarHost {
    bridge: AvatarOverlayBridge;
    makeDrawing: () => Promise<AvatarDrawing>;
    now: () => number;
    frame: (callback: () => void) => number;
    cancelFrame: (handle: number) => void;
    size: () => { width: number; height: number; ratio: number };
    onResize: (callback: () => void) => () => void;
    seed: number;
}

// The code of a model that could not be shown, as the shell or scene.ts gave it.
export const problemOf = (error: unknown): string => {
    const code = typeof error === "string" ? error
        : typeof error === "object" && error !== null && "code" in error && typeof error.code === "string" ? error.code : "";
    return code || "avatar_model_unreadable";
};

// A running avatar: calling it stops it and lets everything go; `started` settles once it draws.
export type AvatarRun = (() => void) & { started: Promise<void> };

export const startAvatar = (host: AvatarHost): AvatarRun => {
    const { bridge } = host;
    let alive = true;
    let drawing: AvatarDrawing | null = null;
    let handle: number | null = null;
    let unlisten: (() => void) | null = null;
    let stopResize: (() => void) | null = null;
    const motion = new AvatarMotion(host.seed, host.now());
    let lastCue = 0;
    let revision = -1;
    let last = host.now();

    const report = (code: string) => {
        // The file's name and contents are not logged; the code says what went wrong.
        console.warn("The avatar's model could not be shown", code);
        void bridge.report(code).catch(() => {});
    };

    const showModel = async (snapshot: AvatarSnapshot) => {
        if (snapshot.model_revision === revision || !drawing) return;
        revision = snapshot.model_revision;
        if (!snapshot.has_model) {
            drawing.unload();
            return;
        }
        try {
            const bytes = await bridge.model();
            if (alive && revision === snapshot.model_revision) await drawing.load(bytes);
        } catch (error) {
            if (!alive) return;
            drawing.unload();
            report(problemOf(error));
        }
    };

    // Models load one after another, apart from the cues: a slow model does not hold them up.
    let loading = Promise.resolve();
    // Reads run one after another, so the cues are heard in their order.
    let reading = Promise.resolve();
    const read = () => {
        reading = reading.then(async () => {
            if (!alive) return;
            let snapshot: AvatarSnapshot;
            try {
                snapshot = await bridge.snapshot(lastCue);
            } catch (error) {
                console.warn("The avatar could not read its cues", error);
                return;
            }
            // Cues were dropped: only the last one still says what the avatar shows. If an answer
            // stopped among the cues kept, that stop is heard first, so the stopped answer's audio
            // does not go on moving the mouth; while the answer goes on, its audio is kept.
            const last = snapshot.cues.at(-1);
            const stop = snapshot.reset ? snapshot.cues.slice(0, -1).findLast(value => { const cue = readCue(value); return cue !== null && cue.state !== "speaking"; }) : undefined;
            const cues = snapshot.reset ? [...(stop !== undefined ? [stop] : []), ...(last !== undefined ? [last] : [])] : snapshot.cues;
            for (const value of cues) {
                const cue = readCue(value);
                if (cue) motion.hear(cue, host.now());
            }
            lastCue = snapshot.last_cue;
            if (snapshot.model_revision !== revision) loading = loading.then(() => showModel(snapshot));
        });
        return reading;
    };

    const resize = () => {
        const { width, height, ratio } = host.size();
        drawing?.resize(width, height, ratio);
    };
    const tick = () => {
        if (!alive) return;
        const at = host.now();
        drawing?.render(motion.frame(at), Math.min(0.1, Math.max(0, (at - last) / 1000)));
        last = at;
        handle = host.frame(tick);
    };

    const started = (async () => {
        try {
            drawing = await host.makeDrawing();
        } catch (error) {
            // No WebGL: nothing can be drawn, and the main window is told.
            console.warn("The avatar could not start drawing", error);
            report("avatar_model_unreadable");
            return;
        }
        if (!alive) {
            drawing.dispose();
            drawing = null;
            return;
        }
        resize();
        stopResize = host.onResize(resize);
        try {
            const stop = await bridge.onChanged(() => { void read(); });
            if (alive) unlisten = stop;
            else stop();
        } catch (error) {
            console.warn("The avatar could not listen for its cues", error);
        }
        await read();
        if (alive) handle = host.frame(tick);
    })();

    const stop = () => {
        alive = false;
        unlisten?.();
        stopResize?.();
        if (handle !== null) host.cancelFrame(handle);
        drawing?.dispose();
        drawing = null;
    };
    return Object.assign(stop, { started });
};
