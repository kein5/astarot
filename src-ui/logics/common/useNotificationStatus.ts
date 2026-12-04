import type { ReactNode } from "react";
import { updateStore_NotificationStatus, useStore_NotificationStatus } from "@store";
import type { NotificationOptions, NotificationStatus } from "@store";
import { toast } from "react-toastify";
import { noticesQuiet } from "./noticeScope.ts";

export type NotificationKind = "warning" | "error" | "success";

// The notice the snackbar shows next.
const noticeOf = (status: NotificationKind, message: ReactNode, options: NotificationOptions): NotificationStatus => ({
    status,
    is_open: true,
    category_id: options.category_id ?? null,
    message,
    options,
});

// The notices of a function outside React (a receive handler, #1326), as the hook's below.
const showNotice = (status: NotificationKind, message: ReactNode, options: NotificationOptions = {}) => {
    // A line that answers the other window's request: that window says it (#1236).
    if (noticesQuiet()) return;
    updateStore_NotificationStatus(noticeOf(status, message, options));
};
export const notices = {
    warning: (message: ReactNode, options?: NotificationOptions) => showNotice("warning", message, options),
    error: (message: ReactNode, options?: NotificationOptions) => showNotice("error", message, options),
    success: (message: ReactNode, options?: NotificationOptions) => showNotice("success", message, options),
};

export const useNotificationStatus = () => {
    const { currentNotificationStatus, updateNotificationStatus } = useStore_NotificationStatus();
    const showNotification = (status: NotificationKind, message: ReactNode, options: NotificationOptions = {}) => {
        // A line that answers the other window's request: that window says it (#1236).
        if (noticesQuiet()) return;
        updateNotificationStatus(noticeOf(status, message, options));
    };

    const showNotification_Warning = (message: ReactNode, options?: NotificationOptions) => showNotification("warning", message, options);
    const showNotification_Error = (message: ReactNode, options?: NotificationOptions) => showNotification("error", message, options);
    const showNotification_Success = (message: ReactNode, options?: NotificationOptions) => showNotification("success", message, options);

    // Close one notification by its category_id (the snackbar uses it as the toast id).
    // A notification that never hides blocks a new one with the same id, so close it first.
    const dismissNotification = (category_id: string) => toast.dismiss(category_id);

    const closeNotification = () => {
        updateNotificationStatus((prev) => ({
            ...prev.data,
            is_open: false,
        }));
    };

    return {
        currentNotificationStatus,
        updateNotificationStatus,

        showNotification_Warning,
        showNotification_Error,
        showNotification_Success,
        closeNotification,
        dismissNotification,
    };
};
