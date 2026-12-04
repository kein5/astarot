import { useEffect } from "react";
import { useI18n } from "@useI18n";
import { useStore_MessageLogs, updateStore_MessageLogs } from "@store";
import { noteVrchatPresence } from "../../../../logics/common/vrchatDelivery.ts";
import { useVrchatPresence } from "./VrchatPresence";

// The main window's line above the log on turning OSC on in VRChat (#1515). The empty
// conversation says it under its greeting (VrchatOscHint); once the log has rows, the greeting is
// gone, and this line says the same, small, above the log while no VRChat with OSC on is found. It
// is a state, as that line is: it goes away by itself when VRChat is found, and is not drawn while
// the app cannot tell. It asks again every few seconds while the log has rows; while it is empty
// the empty conversation's line asks.
// It also notes on each message of the user's own that left whether VRChat was found then
// (vrchatDelivery.ts), so the log says "VRChat not found" for it instead of "Sent". The main window
// only: the VR panel shares the log and neither asks nor notes.
export const VrchatLogLine = ({ className }: { className?: string }) => {
    const { t } = useI18n();
    const { currentMessageLogs } = useStore_MessageLogs();
    const rows = currentMessageLogs.data;
    const { state } = useVrchatPresence({ ask: rows.length > 0 });
    useEffect(() => {
        if (noteVrchatPresence(rows, state) === rows) return;
        updateStore_MessageLogs(current => noteVrchatPresence(current.data, state));
    }, [rows, state]);
    return state === "not_found" && rows.length > 0 ? <p className={className}>{t("studio.empty_vrchat_hint")}</p> : null;
};
