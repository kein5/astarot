import clsx from "clsx";
import type { ReactNode } from "react";
import type { ForecastBar, ForecastView } from "../../../logics/resources/resourceForecast.ts";
import { UsageBar } from "./UsageBar";
import * as styles from "./ForecastBars.css.ts";
import * as bar from "./UsageBar.css.ts";

// What turning a switch on is predicted to add (#1925): for each memory, a bar of what is in use now
// (the switches on, and a process a stop left running, #2136) with what this one adds stacked on
// it, striped, the mark of the limit that leaves room for VRChat and the mark of the whole memory;
// under it, every figure in words. Then the CPU's level and, beside chat reading, a warning. The
// tooltip of a switch that is off shows it, where it is only drawn and the switch's description
// carries the same words (`said`), and the dialog of a switch safe mode holds off, where its words
// are read as they are.
export const ForecastBars = ({ view }: { view: ForecastView }) => (
    <div className={styles.body} data-forecast>
        <p className={styles.title}>{view.title}</p>
        {view.bars.map(item => <ForecastRow key={item.kind} item={item} />)}
        {view.notes.map(note => <p key={note} className={styles.note}>{note}</p>)}
        <p className={styles.cpu}>{view.cpu}</p>
        {view.with_chat_reading && <p className={styles.note}>{view.with_chat_reading}</p>}
    </div>
);

const ForecastRow = ({ item }: { item: ForecastBar }) => (
    <div className={styles.row} data-kind={item.kind} data-verdict={item.verdict}>
        <p className={styles.name}>{item.name}</p>
        <UsageBar segments={item.segments} capacity={item.capacity_at}
            line={item.line_at === null ? null : { at: item.line_at, over: item.verdict !== "within" }} />
        <ul className={styles.legend}>
            <li><span className={clsx(styles.swatch, bar.tone.in_use)} />{item.in_use}</li>
            <li>{item.total && <span className={clsx(styles.swatch, bar.tone.candidate)} />}{item.adds}</li>
            {item.total && <li>{item.total}</li>}
        </ul>
        <ul className={styles.legend}>
            {item.line && <li><span className={styles.line_swatch} />{item.line}</li>}
            <li><span className={styles.capacity_swatch} />{item.capacity}</li>
        </ul>
        {item.verdict_text && <p className={styles.verdict}>
            <span className={clsx(styles.swatch, bar.tone[item.verdict === "past" ? "past" : "over_line"])} />{item.verdict_text}
        </p>}
    </div>
);

// A switch's tooltip with the forecast under its other words, if it has any.
export const forecastTooltip = (words: string | null | undefined, view: ForecastView): ReactNode => (
    <span className={styles.tooltip}>
        {words && <span className={styles.words}>{words}</span>}
        <ForecastBars view={view} />
    </span>
);
