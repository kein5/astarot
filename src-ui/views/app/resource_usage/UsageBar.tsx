import clsx from "clsx";
import type { ForecastTone } from "../../../logics/resources/resourceForecast.ts";
import * as styles from "./UsageBar.css.ts";

// What a piece of a bar stands for, which gives it its colour: a part of the app (the flow panel's
// colours), or what every other program uses; in a forecast (#1925), what is on and what a switch
// would add.
export type UsageTone = "speech" | "conversion" | "other" | "others" | ForecastTone;

export interface UsageBarProps {
    // The pieces from the left, each as a share of the bar's width (0 to 1).
    segments: readonly { key: string; tone: UsageTone; share: number }[];
    // Where the budget line is, as a share of the bar's width; over: the app is past it.
    line?: { at: number; over: boolean } | null;
    // Where the whole memory ends, as a share of the bar's width (#1925): a forecast's total may run
    // past it.
    capacity?: number | null;
}

// A memory as one bar: its whole width is the memory's size, the app's parts and the other
// programs' use fill it from the left, and a mark stands where the line left for VRChat is
// (#1924). A forecast also marks where the whole memory ends (#1925). Only drawn: the words beside
// it say every figure, so it is hidden from screen readers.
export const UsageBar = ({ segments, line = null, capacity = null }: UsageBarProps) => (
    <span className={styles.bar} aria-hidden="true">
        <span className={styles.track}>
            {segments.map(segment => (
                <span key={segment.key} className={clsx(styles.segment, styles.tone[segment.tone])}
                    style={{ width: `${Math.min(1, Math.max(0, segment.share)) * 100}%` }} />
            ))}
        </span>
        {line && <span className={styles.line} data-over={line.over} style={{ left: `${Math.min(1, Math.max(0, line.at)) * 100}%` }} />}
        {capacity !== null && <span className={styles.capacity} data-capacity style={{ left: `${Math.min(1, Math.max(0, capacity)) * 100}%` }} />}
    </span>
);
