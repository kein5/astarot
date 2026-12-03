// The AI's avatar window (#977) with its real drawing, over a VRM made in the page (testVrm.ts) in
// place of the user's file, for avatarOverlay.spec.ts. The test hands the cues through
// window.avatarCue, as the main window does through the shell. The body's data says what happened:
// data-avatar is "loaded" once the model shows, or "failed:<code>" when it was reported; after
// window.avatarCount() data-drawn is the number of pixels the next frame painted.
import { createRoot } from "react-dom/client";
import "../../../src-ui/views/avatar_overlay/page.css";
import { AvatarOverlay } from "../../../src-ui/views/avatar_overlay/AvatarOverlay";
import { AvatarScene } from "../../../src-ui/logics/avatarOverlay/scene";
import type { AvatarOverlayBridge } from "../../../src-ui/logics/avatarOverlay/bridge";
import type { AvatarDrawing } from "../../../src-ui/logics/avatarOverlay/startAvatar";
import { testVrm } from "./testVrm";

const data = document.body.dataset;
const cues: unknown[] = [];
let changed = () => {};
let count = false;
const testWindow = window as unknown as { avatarCue: (cue: unknown) => void; avatarCount: () => void };
testWindow.avatarCue = cue => { cues.push(cue); changed(); };
testWindow.avatarCount = () => { count = true; };

const bridge: AvatarOverlayBridge = {
    snapshot: async after => ({ model_revision: 1, has_model: true, last_cue: cues.length, reset: false, cues: cues.slice(after) }),
    model: async () => testVrm(),
    report: async code => { data.avatar = `failed:${code}`; },
    onChanged: async callback => { changed = callback; return () => {}; },
};

// The pixels a frame painted, read straight after it was drawn, before the browser shows it.
const painted = (canvas: HTMLCanvasElement) => {
    const gl = canvas.getContext("webgl2") ?? canvas.getContext("webgl");
    if (!gl) return -1;
    const pixels = new Uint8Array(gl.drawingBufferWidth * gl.drawingBufferHeight * 4);
    gl.readPixels(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
    let shown = 0;
    for (let at = 3; at < pixels.length; at += 4) if (pixels[at] > 0) shown++;
    return shown;
};

const makeDrawing = async (canvas: HTMLCanvasElement): Promise<AvatarDrawing> => {
    const scene = new AvatarScene(canvas);
    return {
        load: async bytes => { await scene.load(bytes); data.avatar = "loaded"; },
        unload: () => scene.unload(),
        resize: (width, height, ratio) => scene.resize(width, height, ratio),
        render: (face, delta) => {
            scene.render(face, delta);
            if (count) { count = false; data.drawn = String(painted(canvas)); }
        },
        dispose: () => scene.dispose(),
    };
};

const root = document.getElementById("root");
if (root) createRoot(root).render(<AvatarOverlay bridge={bridge} makeDrawing={makeDrawing} />);
