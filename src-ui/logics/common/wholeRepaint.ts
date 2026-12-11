// A transparent window while WebKitGTK draws without the GPU (src-tauri/src/whole_repaint.rs).
// From WebKitGTK 2.54 that drawing clears the whole frame and then draws only what changed, so a
// transparent page keeps only its last change. The app's shell says when a page is in that case.
// The page then changes a layer as large as the window on every frame, so that every frame draws
// all of it. The layer lies behind everything else and draws nothing that shows: its two colours
// are black at an alpha of 1/255, and they differ only by a blue that this alpha brings to 0. They
// differ all the same, so each change repaints the layer, and with it the whole window. A browser
// has no shell: there is no global, and nothing changes.
export const WHOLE_REPAINT_GLOBAL = "__ASTAROT_REPAINT_WHOLE__";

export const WHOLE_REPAINT_COLOURS = ["rgb(0 0 0 / 0.004)", "rgb(0 0 1 / 0.004)"] as const;

// Whether the shell asked this page to draw itself whole on every frame.
export const repaintsWhole = (scope: object = globalThis): boolean => Reflect.get(scope, WHOLE_REPAINT_GLOBAL) === true;

// The frames to change the layer on: the browser's animation frames, which stop while the window is
// hidden.
export type Frames = { request: (step: () => void) => number; cancel: (handle: number) => void };

const animationFrames = (): Frames => ({
    request: step => requestAnimationFrame(step),
    cancel: handle => cancelAnimationFrame(handle),
});

// Puts the layer behind the page's content and changes it on every frame. The answer stops the
// changes and takes the layer away.
export const startWholeRepaint = (page: Pick<Document, "createElement" | "body"> = document, frames: Frames = animationFrames()): (() => void) => {
    const layer = page.createElement("div");
    layer.setAttribute("aria-hidden", "true");
    Object.assign(layer.style, { position: "fixed", inset: "0", zIndex: "-1", pointerEvents: "none" });
    page.body.prepend(layer);
    let shown = 0;
    let handle = 0;
    const step = () => {
        shown = 1 - shown;
        layer.style.backgroundColor = WHOLE_REPAINT_COLOURS[shown];
        handle = frames.request(step);
    };
    step();
    return () => {
        frames.cancel(handle);
        layer.remove();
    };
};

// What a page that is transparent runs while it shows: the layer when the shell asked for it, and
// otherwise nothing. The answer, if any, stops it.
export const keepRepaintingWhole = (scope: object = globalThis): (() => void) | undefined =>
    repaintsWhole(scope) ? startWholeRepaint() : undefined;
