import { useEffect, useRef } from "react";
import { avatarOverlayBridge } from "../../logics/avatarOverlay/bridge.ts";
import type { AvatarOverlayBridge } from "../../logics/avatarOverlay/bridge.ts";
import { startAvatar } from "../../logics/avatarOverlay/startAvatar.ts";
import type { AvatarDrawing } from "../../logics/avatarOverlay/startAvatar.ts";
import * as styles from "./AvatarOverlay.css.ts";

// scene.ts draws with three.js, which only this page loads.
const drawWithThree = async (canvas: HTMLCanvasElement): Promise<AvatarDrawing> => {
    const { AvatarScene } = await import("../../logics/avatarOverlay/scene.ts");
    return new AvatarScene(canvas);
};

export interface AvatarOverlayProps {
    bridge?: AvatarOverlayBridge;
    makeDrawing?: (canvas: HTMLCanvasElement) => Promise<AvatarDrawing>;
}

// The AI's avatar over the desktop (#977). The window lets clicks through and never has the focus,
// so nothing here can be operated: it draws the model the main window named, moved by the cues the
// main window hands over (startAvatar.ts). A model that cannot be shown is reported to the main
// window, which says why.
export const AvatarOverlay = ({ bridge = avatarOverlayBridge, makeDrawing = drawWithThree }: AvatarOverlayProps) => {
    const canvas = useRef<HTMLCanvasElement>(null);
    useEffect(() => {
        const element = canvas.current;
        if (!element) return undefined;
        return startAvatar({
            bridge,
            makeDrawing: () => makeDrawing(element),
            now: () => performance.now(),
            frame: callback => requestAnimationFrame(() => callback()),
            cancelFrame: handle => cancelAnimationFrame(handle),
            size: () => ({ width: window.innerWidth, height: window.innerHeight, ratio: window.devicePixelRatio || 1 }),
            onResize: callback => {
                window.addEventListener("resize", callback);
                return () => window.removeEventListener("resize", callback);
            },
            seed: Math.floor(Math.random() * 0xffff_ffff),
        });
    }, [bridge, makeDrawing]);
    return <canvas ref={canvas} className={styles.canvas} />;
};
