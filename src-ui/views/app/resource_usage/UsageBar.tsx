import clsx from "clsx";
import * as styles from "./UsageBar.css.ts";

// What a piece of a bar stands for, which gives it its colour: a part of the app (the flow panel's
// colours), or what every other program uses.
export type UsageTone = "speech" | "conversion" | "other" | "others";

export interface UsageBarProps {
    // The pieces from the left, each as a share of the bar's width (0 to 1).
    segments: readonly { key: string; tone: UsageTone; share: number }[];
    // Where the budget line is, as a share of the bar's width; over: the app is past it.
    line?: { at: number; over: boolean } | null;
}

// A memory as one bar: its whole width is the memory's size, the app's parts and the other
// programs' use fill it from the left, and a mark stands where the line left for VRChat is
// (#1924). Only drawn: the words beside it say every figure, so it is hidden from screen readers.
export const UsageBar = ({ segments, line = null }: UsageBarProps) => (
    <span className={styles.bar} aria-hidden="true">
        <span className={styles.track}>
            {segments.map(segment => (
                <span key={segment.key} className={clsx(styles.segment, styles.tone[segment.tone])}
                    style={{ width: `${Math.min(1, Math.max(0, segment.share)) * 100}%` }} />
            ))}
        </span>
        {line && <span className={styles.line} data-over={line.over} style={{ left: `${Math.min(1, Math.max(0, line.at)) * 100}%` }} />}
    </span>
);
