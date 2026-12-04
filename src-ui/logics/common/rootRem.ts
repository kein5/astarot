// One rem in CSS pixels, for a part that places itself in pixels from sizes given in rem: the root
// element's font size, 62.5% (10px at the browser's 16px) by root.css and grown with the UI size
// (UiSizeController). 10 when the size does not read as a number, or reads as 0.
export const rootRem = (): number => Number.parseFloat(getComputedStyle(document.documentElement).fontSize) || 10;
