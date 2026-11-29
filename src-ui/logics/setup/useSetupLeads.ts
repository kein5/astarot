import { createDomainStore } from "../state/createDomainStore.ts";
import type { SwitchBlockId } from "../main/switchBlocks";

// The main screen's switches the first-run setup leads to (#955): after "Done", the switches of
// the features it prepared stand out until each is turned on. Kept for this run only: the UI
// saves no state of its own (docs/spec/data-and-persistence.md).
const setupLeads = createDomainStore<{ leads: readonly SwitchBlockId[] }>("setupLeads", { leads: [] });

// The switches to lead to, in place of any before.
const lead = (ids: readonly SwitchBlockId[]) => setupLeads.set("leads", [...new Set(ids)]);
// A switch turned on no longer stands out.
const settle = (id: SwitchBlockId) => setupLeads.set("leads", previous => previous.includes(id) ? previous.filter(item => item !== id) : previous);

export const useSetupLeads = () => ({ leads: setupLeads.useValue("leads"), lead, settle });
