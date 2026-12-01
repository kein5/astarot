// One rem in CSS pixels, for a part that places itself in pixels from sizes given in rem: the root
// element's font size (the app sets it to 62.5%, 10px at the browser's 16px, and grows it with the
// UI size). 10 when the size does not read as a number, or reads as 0. Segal's own copy of the
// app's src-ui/logics/common/rootRem.ts: a Segal source imports nothing of the app's.
export const rootRem = (): number => Number.parseFloat(getComputedStyle(document.documentElement).fontSize) || 10;
