import clsx from "clsx";
import { useI18n } from "@useI18n";
import { resourceView, type MemoryRow, type ResourceUsage } from "../../../logics/resources/resourceUsage.ts";
import { UsageBar } from "./UsageBar";
import * as styles from "./ResourceBreakdown.css.ts";
import * as bar from "./UsageBar.css.ts";

// What the app uses of the PC now, part by part (#1924): the level in words, then the GPU memory,
// the main memory and the processor. Each memory has a bar as wide as its size, the app's parts and
// the other programs' use in it, and the line that leaves room for VRChat; the words under it say
// every figure. The main window opens it from the readout at the foot of its rail; the VR panel
// shows it in a window of its own. A screen reader is told when the level changes, politely, and
// not the figures, which change at every reading.
export const ResourceBreakdown = ({ usage }: { usage: ResourceUsage | null | undefined }) => {
    const { t } = useI18n();
    const view = resourceView(usage, t);
    if (view.state !== "ready") return <p className={styles.state} role="status">{t(`resource_usage.state.${view.state}`)}</p>;
    return <div className={styles.body}>
        {view.level && <div className={styles.level} data-usage-level={view.level} role="status">
            <p className={styles.level_word}><span className={styles.dot} aria-hidden="true" />{t(`resource_usage.level.${view.level}`)}</p>
            <p className={styles.level_note}>{t(`resource_usage.level_note.${view.level}`)}</p>
        </div>}
        <ul className={styles.rows}>
            {view.rows.map(row => <MemoryItem key={row.kind} row={row} />)}
            {view.cpu && <li className={styles.row}>
                <p className={styles.head}><span className={styles.name}>{t("resource_usage.cpu.title")}</span></p>
                <p className={styles.app}>{t("resource_usage.cpu.app", { amount: view.cpu.total })}</p>
                {view.cpu.parts.length > 0 && <ul className={styles.parts}>
                    {view.cpu.parts.map(part => <li key={part.part}>
                        <span className={clsx(styles.swatch, bar.tone[part.part])} aria-hidden="true" />{part.text}
                    </li>)}
                </ul>}
            </li>}
        </ul>
    </div>;
};

const MemoryItem = ({ row }: { row: MemoryRow }) => {
    const { t } = useI18n();
    return <li className={styles.row} data-kind={row.kind}>
        <p className={styles.head}>
            <span className={styles.name}>{row.name}</span>
            {row.device && <span className={styles.device}>{row.device}</span>}
        </p>
        <p className={styles.app}>{t("resource_usage.app", { amount: row.app })}</p>
        {(row.segments.length > 0 || row.line_at !== null) && <UsageBar
            segments={row.segments.map(segment => ({ key: segment.part, tone: segment.part, share: segment.share }))}
            line={row.line_at === null ? null : { at: row.line_at, over: row.over_line }} />}
        {(row.parts.length > 0 || row.others) && <ul className={styles.parts}>
            {row.parts.map(part => <li key={part.part}>
                <span className={clsx(styles.swatch, bar.tone[part.part])} aria-hidden="true" />{part.text}
            </li>)}
            {row.others && <li><span className={clsx(styles.swatch, bar.tone.others)} aria-hidden="true" />{row.others}</li>}
        </ul>}
        {row.whole && <p className={styles.fact} data-full={row.nearly_full}>{row.whole}</p>}
        {row.line && <p className={styles.fact} data-over={row.over_line}>
            <span className={styles.line_swatch} aria-hidden="true" />{row.line}
        </p>}
    </li>;
};
