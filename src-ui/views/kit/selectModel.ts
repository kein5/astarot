// What the kit's Select (Select.tsx) reads from the field it draws, apart from drawing it: the
// words of the chosen option, and whether the field cuts them short. Plain functions of the parts
// they are handed, so they are tested without a page.

// The part of the field that shows the chosen option where the engine lets the page draw the field
// (`appearance: base-select`, WebView2): a button the select takes as its own, which ends a long
// value with an ellipsis (Field.css.ts).
export const VALUE_SLOT = "native-select-value";

// A select as far as these functions read it.
export interface SelectLike {
    readonly selectedOptions: ArrayLike<{ readonly textContent: string | null }>;
    readonly clientWidth: number;
    querySelector: (selector: string) => { readonly scrollWidth: number; readonly clientWidth: number } | null;
}

// The field's padding and font, as the page computed them.
export interface FieldStyle {
    readonly paddingLeft: string;
    readonly paddingRight: string;
    readonly fontStyle: string;
    readonly fontWeight: string;
    readonly fontSize: string;
    readonly fontFamily: string;
}

// How wide the words are in a font (the canvas's measure in the page).
export type MeasureWords = (words: string, font: string) => number;

// The words of the chosen option, without the spaces around them; "" while the select has no
// options yet.
export const chosenWords = (select: Pick<SelectLike, "selectedOptions">): string =>
    (select.selectedOptions[0]?.textContent ?? "").trim();

// Whether the field shows fewer than all of its words. Where the page draws the value, its own box
// says so: it is narrower than the words it holds. Where the system draws the field (WebKitGTK), it
// clips the value to the field's inside, left of the chevron's room; the words are measured in the
// field's font against that room.
export function wordsCut(select: Pick<SelectLike, "clientWidth" | "querySelector">, words: string, style: () => FieldStyle, measure: MeasureWords): boolean {
    if (!words) return false;
    const value = select.querySelector(`[data-slot="${VALUE_SLOT}"]`);
    if (value) return value.scrollWidth > value.clientWidth;
    const field = style();
    const room = select.clientWidth - (Number.parseFloat(field.paddingLeft) || 0) - (Number.parseFloat(field.paddingRight) || 0);
    return measure(words, `${field.fontStyle} ${field.fontWeight} ${field.fontSize} ${field.fontFamily}`) > room;
}
