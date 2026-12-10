import { getDefaultStore } from "jotai";
import { Atom_ResourceForecast, sessionRegistry, useStore_ResourceForecast } from "@store";
import { sendCommand } from "../common/ipcClient.ts";
import { readResourceForecast } from "./resourceForecast.ts";
import { registerReceivers } from "../state/domainReceivers.ts";

// What turning each switch on is predicted to add (#1925), registered for the switches' bars
// (domainReceivers.ts, #1326).
const resourceForecast = {
    // Polled every 2 s while the main window is in sight (ResourceUsageController). The switches draw
    // again only when the answer changes.
    updateResourceForecast: (result: unknown) => {
        const forecast = readResourceForecast(result);
        if (!forecast) return;
        const atoms = getDefaultStore();
        const previous = atoms.get(Atom_ResourceForecast);
        if (previous.state === "ok" && JSON.stringify(previous.data) === JSON.stringify(forecast)) return;
        atoms.set(Atom_ResourceForecast, { state: "ok", data: forecast });
    },
};
registerReceivers(getDefaultStore(), "resourceForecast", { "/get/data/resource_forecast": resourceForecast.updateResourceForecast });

// One read now, beside the poll's: its answer comes back as the poll's do. Safe mode's dialog asks
// for it when the forecast it has is a moment older than the hold it says why for.
const readResourceForecastNow = () => {
    if (!sessionRegistry.backend_stopped) void sendCommand("/get/data/resource_forecast");
};

export const useResourceForecast = () => {
    const { currentResourceForecast } = useStore_ResourceForecast();
    return { currentResourceForecast, updateResourceForecast: resourceForecast.updateResourceForecast, readResourceForecastNow };
};
