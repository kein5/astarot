// The input box's share of the main column. No DOM is touched here: MessageContainer reads the
// heights of its parts and the column's padding, and hands them in, in CSS pixels.
export interface ColumnHeights {
    // The padding at the column's foot, below the input box.
    paddingBottom: number;
    // The log above the separator.
    log: number;
    // The separator between them; the column counts its height twice.
    separator: number;
    // The input box below it.
    inputBox: number;
}

// The input box's height in percent of the column, for the separator dragged to `position`: how far
// the pointer is above the foot of the page, as react-resizable-layout gives it (axis y, reversed,
// with no container).
export const inputBoxRatio = (position: number, { paddingBottom, log, separator, inputBox }: ColumnHeights): number =>
    ((position - paddingBottom) / (log + separator * 2 + inputBox)) * 100;
