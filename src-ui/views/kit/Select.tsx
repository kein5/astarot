import { useLayoutEffect, useRef, useState } from "react";
import type { ChangeEvent, ComponentProps, Ref } from "react";
import clsx from "clsx";
import { Tooltip } from "../common_components/tooltip/Tooltip.tsx";
import { chevron, field, selectValue, selectWrap } from "./Field.css.ts";
import { VALUE_SLOT, chosenWords, wordsCut } from "./selectModel.ts";
import type { MeasureWords } from "./selectModel.ts";

export type SelectProps = ComponentProps<"select"> & { invalid?: boolean };
export type SelectOptionProps = ComponentProps<"option">;
export type SelectOptGroupProps = ComponentProps<"optgroup">;

// Whether the engine lets the page draw the select's field and list (WebView2); WebKitGTK draws
// them itself. Field.css.ts asks the same question for the styles.
const PAGE_DRAWS_FIELD = typeof CSS !== "undefined" && typeof CSS.supports === "function" && CSS.supports("appearance: base-select");

// One canvas measures the words of every select the system draws (wordsCut).
let measurer: CanvasRenderingContext2D | null | undefined;
const measure: MeasureWords = (words, font) => {
    measurer ??= document.createElement("canvas").getContext("2d");
    if (!measurer) return 0;
    measurer.font = font;
    return measurer.measureText(words).width;
};

// The select the caller's ref is given, as well as the kit's own.
const handTo = <T,>(ref: Ref<T> | undefined, node: T | null) => {
    if (typeof ref === "function") ref(node);
    else if (ref) ref.current = node;
};

// A native <select> in the field's clothes. It stays the engine's own control, so screen readers
// and the VR panel's pointer behave as they do everywhere else; where the engine can style the open
// list (`appearance: base-select`, WebView2) the list is in the app's look and a long choice wraps
// in it, elsewhere the system draws it (Field.css.ts). Radix Select was left out of this experiment
// because it writes a <style> element at run time (see docs/design/components/README.md). It is
// shadcn/ui's NativeSelect (DESIGN.md): the same parts, named by the same data-slot. A ref is
// one of the props and goes on to the <select>.
//
// A value longer than the field ends in an ellipsis inside it, clear of the chevron (#1534), and
// the field's tooltip then shows all of it; a value that fits has no tooltip, as the words are in
// sight. Where the page draws the field, the select's own button shows the chosen option's words;
// they are read from the options after every drawing and every choice, so a renamed option (a
// language switch) is shown at once.
export function Select({ invalid = false, className, children, ref, onChange, ...rest }: SelectProps) {
    const own = useRef<HTMLSelectElement | null>(null);
    const [words, setWords] = useState("");
    useLayoutEffect(() => { if (own.current) setWords(chosenWords(own.current)); });
    const choose = (event: ChangeEvent<HTMLSelectElement>) => {
        onChange?.(event);
        setWords(chosenWords(event.currentTarget));
    };
    const keep = (node: HTMLSelectElement | null) => {
        own.current = node;
        handTo(ref, node);
    };
    // Asked by the tooltip about the select it wraps.
    const shown = (control: Element) => !wordsCut(control, words, () => getComputedStyle(control), measure);
    return (
        <span className={selectWrap} data-slot="native-select-wrapper">
            <Tooltip bare title={words} inSight={shown}>
                <select
                    data-slot="native-select"
                    aria-invalid={invalid || undefined}
                    className={clsx(field({ kind: "select" }), className)}
                    ref={keep}
                    onChange={choose}
                    {...rest}
                >
                    {/* Only a picture of the words: screen readers hear them as the select's value. */}
                    {PAGE_DRAWS_FIELD && <button type="button" data-slot={VALUE_SLOT} className={selectValue} tabIndex={-1} aria-hidden="true">{words}</button>}
                    {children}
                </select>
            </Tooltip>
            <svg className={chevron} data-slot="native-select-icon" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
                <path d="M2 4.25 6 8l4-3.75" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
        </span>
    );
}

// NativeSelectOption and NativeSelectOptGroup: a plain <option> and <optgroup> that name
// themselves. The rows' colours come from the wrapper (Field.css.ts), so these add no class.
export function SelectOption(props: SelectOptionProps) {
    return <option data-slot="native-select-option" {...props} />;
}

export function SelectOptGroup(props: SelectOptGroupProps) {
    return <optgroup data-slot="native-select-optgroup" {...props} />;
}
