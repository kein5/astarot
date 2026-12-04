import type { ProxyState } from "../../logics/talk_ai/talkAi.ts";
import * as styles from "./TalkAiStrip.css.ts";

// What an open proxy session does, by a shape of its own beside its words (#1565): never by colour
// alone. Listening is an ear's curve, deciding three dots, answering a speaker with its waves,
// holding back two pause bars, muted a speaker crossed out, paused by the limit an hourglass. The
// sending band, the control panel's strip and the pill draw the same marks.
const SHAPES: Readonly<Record<ProxyState, readonly string[]>> = {
    listening: ["M6 13.5c1.5 0 2-1 2.5-2.2.5-1.1 2.5-2 2.5-4.3a4 4 0 0 0-8 0", "M6.5 7a1.5 1.5 0 0 1 3 0"],
    thinking: ["M3.5 8h.01", "M8 8h.01", "M12.5 8h.01"],
    answering: ["M2.5 6v4h2.5l3.5 3V3L5 6z", "M10.5 5.5a3.5 3.5 0 0 1 0 5", "M12.5 3.5a6.5 6.5 0 0 1 0 9"],
    yielded: ["M5.5 3.5v9", "M10.5 3.5v9"],
    muted: ["M2.5 6v4h2.5l3.5 3V3L5 6z", "M10.5 6l4 4", "M14.5 6l-4 4"],
    rate_limited: ["M4 2.5h8", "M4 13.5h8", "M4.5 2.5c0 3 7 3 7 5.5s-7 2.5-7 5.5", "M11.5 2.5c0 3-7 3-7 5.5s7 2.5 7 5.5"],
};

export const ProxyStateMark = ({ state }: { state: ProxyState | null }) => {
    const paths = SHAPES[state ?? "listening"];
    return <svg className={styles.stateMark} viewBox="0 0 16 16" aria-hidden="true" data-proxy-mark={state ?? "listening"}>
        {paths.map(path => <path key={path} d={path} />)}
    </svg>;
};
