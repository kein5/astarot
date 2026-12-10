// A request that changes some fields of a setting saved as an object (AR-07 in
// docs/spec/atomicity.md). The core's handlers of these settings take every field and keep the
// saved value of a field sent as null, so the request names each field and leaves the ones it does
// not change at null. A copy of the whole object, as this window last read it, would put back what
// another window, or the overlay's own handle in VR, changed since.

// The fields of the caption logs in VR (`LogWindow::FIELDS` in the core's protocol/input.rs).
export const OVERLAY_LOG_FIELDS = [
    "x_pos", "y_pos", "z_pos", "x_rotation", "y_rotation", "z_rotation", "display_duration", "fadeout_duration", "opacity",
    "ui_scaling", "tracker",
] as const;

// The fields of the captions on the desktop (`DesktopCaptions::FIELDS`).
export const DESKTOP_CAPTION_FIELDS = ["position", "font_size", "display_duration", "opacity"] as const;

export type FieldChanges<F extends string> = Readonly<Record<F, unknown>>;

// Every field of `fields`: the value `changes` gives, or null for one it does not give.
export const fieldChanges = <F extends string>(fields: readonly F[], changes: Readonly<Partial<Record<F, unknown>>>): FieldChanges<F> => {
    const request = {} as Record<F, unknown>;
    for (const name of fields) request[name] = changes[name] ?? null;
    return request;
};
