import type { MessageLogRow } from "../transcription/realtimeCaptionState";

// "Sent" in the log only means that a message left: VRChat does not answer. While the app finds no
// VRChat with OSC on, a message of the user's own that left says "VRChat not found" instead
// (#1515). Whether VRChat was found is noted on the row once, when it is first seen sent, from the
// presence the main window knows then (useVrchatPresence); a later answer does not change it, so a
// message sent before VRChat started still says so after it starts, and one sent while VRChat
// was there still says "Sent" after it is closed. While the check is turned off (#1662), a row is
// noted "check_off" and says "Sent": the app claims nothing about VRChat then.

// The field the row keeps the presence in: the readout's state when the row was first seen sent.
export const VRCHAT_PRESENCE_FIELD = "vrchat_presence";

// A row of the user's own that left for the chatbox: settled as sent, and not kept back because
// sending to VRChat is off (delivery_reason "vrchat_off", which the core says).
const leftForChatbox = (row: MessageLogRow): boolean => row.category === "sent" && row.status === "ok"
    && row.delivery_reason !== "vrchat_off" && row.realtime?.reason !== "vrchat_off";

// The rows with the presence noted on those that left and have none yet; the same array when no
// row needs it, so a caller can tell that nothing changed.
export const noteVrchatPresence = (rows: MessageLogRow[], presence: string): MessageLogRow[] => {
    if (!rows.some(row => leftForChatbox(row) && row[VRCHAT_PRESENCE_FIELD] === undefined)) return rows;
    return rows.map(row => leftForChatbox(row) && row[VRCHAT_PRESENCE_FIELD] === undefined ? { ...row, [VRCHAT_PRESENCE_FIELD]: presence } : row);
};

// Whether the row left while no VRChat with OSC on was found.
export const sentWhileVrchatMissing = (row: MessageLogRow): boolean =>
    leftForChatbox(row) && row[VRCHAT_PRESENCE_FIELD] === "not_found";
