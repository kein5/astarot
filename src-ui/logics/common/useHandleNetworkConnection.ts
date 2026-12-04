import { getDefaultStore } from "jotai";
import i18next from "i18next";
import { isNetworkDisconnected } from "./endpointPrivacy";
import { notices } from "./useNotificationStatus.ts";
import { registerReceivers } from "../state/domainReceivers.ts";

// Whether the network is reachable (/run/connected_network), registered for the network
// connection (domainReceivers.ts, #1326).
export const networkConnection = {
    handleNetworkConnection: (is_network_connected: unknown) => {
        if (isNetworkDisconnected(is_network_connected)) {
            notices.error(i18next.t("network_privacy.disconnected"), {
                hide_duration: 8000,
            });
        }
    },
};
registerReceivers(getDefaultStore(), "handleNetworkConnection", { "/run/connected_network": networkConnection.handleNetworkConnection });
