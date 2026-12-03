import { useEffect } from "react";

export const KeyEventController = () => {
    useEffect(() => {
        const handleKeydown = (event: KeyboardEvent) => {
            // With Shift held or Caps Lock on, the key is "R", and WebView2 still reloads on it (#1705).
            const isR = event.key === "r" || event.key === "R";
            if (
                event.key === "F5" || // Page reload
                event.key === "F10" || // Focus thw window menu (maybe)
                event.key === "F12" || // Open dev tool
                (event.ctrlKey && isR) ||
                (event.metaKey && isR)
            ) {
                event.preventDefault();
            }
        };

        const handleContextmenu = (event: MouseEvent) => {
            event.preventDefault();
        };

        document.addEventListener("keydown", handleKeydown);
        document.addEventListener("contextmenu", handleContextmenu);

        return () => {
            document.removeEventListener("keydown", handleKeydown);
            document.removeEventListener("contextmenu", handleContextmenu);
        };
    }, []);

    return null;
};
