import { getDefaultStore } from "jotai";
import { Atom_ResourceForecast, useStore_ResourceForecast } from "@store";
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

export const useResourceForecast = () => {
    const { currentResourceForecast } = useStore_ResourceForecast();
    return { currentResourceForecast, updateResourceForecast: resourceForecast.updateResourceForecast };
};
