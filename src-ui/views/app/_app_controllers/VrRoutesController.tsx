import { useEffect } from "react";
import { useAtomValue } from "jotai";
import { useStore_VrRoutes } from "@store";
import { vrRoutesAtom } from "../../../logics/routes/useRouteControls.ts";

// Keeps what the VR panel's route window shows (#1077): the routes as the main window works them
// out (useRouteControls.ts), put in the atom that goes to the panel with the rest of its state
// (vrPanelWire.ts).
export const VrRoutesController = () => {
    const { updateVrRoutes } = useStore_VrRoutes();
    const routes = useAtomValue(vrRoutesAtom);
    useEffect(() => { updateVrRoutes(routes); }, [routes]);
    return null;
};
