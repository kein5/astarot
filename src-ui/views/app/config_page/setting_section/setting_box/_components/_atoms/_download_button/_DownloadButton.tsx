import { useI18n } from "@useI18n";
import * as styles from "./_DownloadButton.css.ts";

// One built-in model in the list of a download choice (DownloadModels).
export interface DownloadOption {
    id: string;
    label?: string;
    is_default?: boolean;
    is_downloaded?: boolean;
    // Nothing is published to download yet.
    download_unavailable?: boolean;
}

export interface DownloadButtonProps {
    option: DownloadOption;
    downloadStartFunction?: (id: string) => void;
}

// What the row of a built-in model shows at its end. The models are the local translation models
// (Whisper's were removed in #288), fetched from the model catalog's review (#1015): this row
// opens the review, and shows no progress of its own (#1052).
export const _DownloadButton = ({option, ...props}: DownloadButtonProps) => {
    const { t } = useI18n();

    const renderContent = () => {
        switch (true) {
            // Nothing to download yet: say so instead of a button that only opens a dead end.
            case !option.is_downloaded && option.download_unavailable === true:
                return <span className={styles.unavailable}>{t("config_page.translation.download_unavailable")}</span>;
            case !option.is_downloaded:
                return (
                    <button
                        className={styles.download_button}
                        onClick={() => props.downloadStartFunction?.(option.id)}
                    >
                        <p className={styles.download_button_label}>{t("model_downloads.review")}</p>
                    </button>
                );
            case option.is_default === true:
                return (
                    <span className={styles.default_badge}>
                        {t("common.default_label")}
                    </span>
                );
            default:
                return null;
        }
    };

    return <div className={styles.download_container}>
        {renderContent()}
    </div>;
};
