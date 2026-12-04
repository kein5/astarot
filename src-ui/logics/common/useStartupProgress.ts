import { useStore_InitProgress } from "@store";

// The engine reports four startup steps (/run/initialization_progress).
export const STARTUP_STEPS = 4;

export interface StartupProgress {
    step: number;
}

// How far the engine's start has come: its step (0 until the first report). The engine fetches no
// model before it is ready: the core has no download at startup (retired in 0.5.0), and the list of
// such downloads here went with #1052.
export const useStartupProgress = (): StartupProgress => {
    const { currentInitProgress } = useStore_InitProgress();
    const reported = Number(currentInitProgress.data);
    return {
        step: Number.isFinite(reported) ? Math.max(0, Math.min(STARTUP_STEPS, Math.floor(reported))) : 0,
    };
};
