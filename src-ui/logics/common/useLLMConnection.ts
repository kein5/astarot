import { getDefaultStore } from "jotai";
import { useStdoutToPython } from "@useStdoutToPython";
import {
    updateStore_IsLMStudioConnected,
    updateStore_IsOllamaConnected,
    useStore_IsLMStudioConnected,
    useStore_IsOllamaConnected,
} from "@store";
import { registerReceivers } from "../state/domainReceivers.ts";

// Whether LM Studio and Ollama answer, as the core read it at start and on each check, registered
// for the connections (domainReceivers.ts, #1326).
const connections = {
    setConnectionStatus_LMStudio: (is_connected: boolean) => { updateStore_IsLMStudioConnected(is_connected); },
    setConnectionStatus_Ollama: (is_connected: boolean) => { updateStore_IsOllamaConnected(is_connected); },
};
registerReceivers(getDefaultStore(), "LLMConnection", {
    "/get/data/connected_lmstudio": connections.setConnectionStatus_LMStudio,
    "/run/lmstudio_connection": connections.setConnectionStatus_LMStudio,
    "/get/data/connected_ollama": connections.setConnectionStatus_Ollama,
    "/run/ollama_connection": connections.setConnectionStatus_Ollama,
});

export const useLLMConnection = () => {
    const { asyncStdoutToPython } = useStdoutToPython();
    const {
        currentIsLMStudioConnected,
        updateIsLMStudioConnected,
        pendingIsLMStudioConnected,
    } = useStore_IsLMStudioConnected();
    const {
        currentIsOllamaConnected,
        updateIsOllamaConnected,
        pendingIsOllamaConnected,
    } = useStore_IsOllamaConnected();

    const checkConnection_LMStudio = () => {
        pendingIsLMStudioConnected();
        asyncStdoutToPython("/run/lmstudio_connection");
    };
    const { setConnectionStatus_LMStudio } = connections;

    const checkConnection_Ollama = () => {
        pendingIsOllamaConnected();
        asyncStdoutToPython("/run/ollama_connection");
    };
    const { setConnectionStatus_Ollama } = connections;

    return {
        currentIsLMStudioConnected,
        updateIsLMStudioConnected,
        setConnectionStatus_LMStudio,
        checkConnection_LMStudio,

        currentIsOllamaConnected,
        updateIsOllamaConnected,
        setConnectionStatus_Ollama,
        checkConnection_Ollama,
    };
};