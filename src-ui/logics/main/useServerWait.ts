import { useEffect, useState } from "react";
import { nextServerWaitChange, serverWaitPhase } from "./serverWait.ts";
import type { ServerStage, ServerWaitPhase } from "./serverWait.ts";

// How long a switch has waited for its server (#1393), as the part of the wait its words follow:
// counted from the moment this window saw the wait begin, null while nothing waits. The switch is
// drawn again only when the part changes, not every second.
export const useServerWaitPhase = (stage: ServerStage | null): ServerWaitPhase | null => {
    const waiting = stage !== null;
    const [since, setSince] = useState<number | null>(null);
    const [, setChanges] = useState(0);
    useEffect(() => {
        if (!waiting) {
            setSince(null);
            return;
        }
        const start = Date.now();
        setSince(start);
        let timer: ReturnType<typeof setTimeout> | undefined;
        const next = () => {
            const after = nextServerWaitChange(Date.now() - start);
            if (after !== null) timer = setTimeout(() => { setChanges(count => count + 1); next(); }, after);
        };
        next();
        return () => clearTimeout(timer);
    }, [waiting]);
    if (!waiting) return null;
    return since === null ? "usual" : serverWaitPhase(Date.now() - since);
};
