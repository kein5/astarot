import { useStore_IsBackendReady } from "@store";

export const useIsBackendReady = () => {
    const { currentIsBackendReady, updateIsBackendReady } = useStore_IsBackendReady();

    return {
        currentIsBackendReady,
        updateIsBackendReady,
    };
};