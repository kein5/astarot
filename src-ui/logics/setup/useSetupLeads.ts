import { createDomainStore } from "../state/createDomainStore.ts";
import type { SwitchBlockId } from "../main/switchBlocks";

// The main screen's switches the first-run setup leads to (#955): after "Done", the switches of
// the features it prepared stand out. Kept for this run only: the UI saves no state of its own
// (docs/spec/data-and-persistence.md).
//
// The lead ends for all of them at once when one of them is turned on, as the user has found where
// they are, or a short while after "Done" (#1526): it is a pointer, not a reminder that stays.
const setupLeads = createDomainStore<{ leads: readonly SwitchBlockId[] }>("setupLeads", { leads: [] });

// How long the switches stand out when none of them is turned on.
export const LEAD_DURATION_MS = 30_000;
let ending: ReturnType<typeof setTimeout> | null = null;
const stopTimer = () => {
    if (ending !== null) clearTimeout(ending);
    ending = null;
};
const end = () => {
    stopTimer();
    setupLeads.set("leads", previous => previous.length === 0 ? previous : []);
};

// The switches to lead to, in place of any before, for LEAD_DURATION_MS at most.
const lead = (ids: readonly SwitchBlockId[]) => {
    stopTimer();
    setupLeads.set("leads", [...new Set(ids)]);
    if (ids.length > 0) ending = setTimeout(end, LEAD_DURATION_MS);
};
// A switch led to that is turned on ends the lead of every switch; another switch changes nothing.
const settle = (id: SwitchBlockId) => {
    if (setupLeads.get("leads").includes(id)) end();
};

export const useSetupLeads = () => ({ leads: setupLeads.useValue("leads"), lead, settle });
