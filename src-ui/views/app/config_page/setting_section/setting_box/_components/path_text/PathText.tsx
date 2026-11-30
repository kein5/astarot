import { Fragment } from "react";
import clsx from "clsx";
import { pathParts } from "./pathParts.ts";
import * as styles from "./PathText.css.ts";

export interface PathTextProps {
    // A path on the user's PC, as the core sends it.
    path: string;
    id?: string;
    className?: string;
}

// A path on the user's PC as text to read, such as where the settings are kept (#1535). Its
// backslashes stay backslashes in any UI font, and a long path breaks onto the next line after a
// separator or between words, never inside a word of a folder's name. The text is the path as it
// is: it is copied and read by screen readers unchanged.
export const PathText = ({ path, id, className }: PathTextProps) => {
    // Each part keyed by where it starts in the path, which no other part shares.
    let start = 0;
    const parts = pathParts(path).map(part => {
        const at = start;
        start += part.length;
        return { at, part };
    });
    return (
        <code id={id} className={clsx(styles.path, className)} data-path-text>
            {parts.map(({ at, part }) => <Fragment key={at}>{at > 0 && <wbr />}{part}</Fragment>)}
        </code>
    );
};
