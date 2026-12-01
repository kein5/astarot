import * as styles from "./AboutVrct.css.ts";
import astarot_logo from "@images/brand/logo.svg";

import vrct_logo_for_about_vrct from "@images/about_vrct/vrct_logo_for_about_vrct.png";

import { useI18n } from "@useI18n";
import { useAppearance } from "@logics_configs";
import { useSoftwareVersion } from "@logics_common";

import { astarot_discord_invite_url, upstream_vrct_document_url } from "@ui_configs";
import { Fold } from "../_components/fold/Fold";

// The official subtitle is the same in every UI language (ADR-011), so it is not translated.
const ASTAROT_SUBTITLE = "Speech, Translation, Accessibility, Revoicing & OCR Toolkit";

// The repository keeps its current name until it is renamed for 0.5.0.
const vrct_vox_url = "https://github.com/kein5/astarot";
const vrct_vox_links = [
    { id: "repository", href: vrct_vox_url },
    { id: "releases", href: `${vrct_vox_url}/releases` },
    { id: "issues", href: `${vrct_vox_url}/issues` },
    { id: "discord", href: astarot_discord_invite_url },
    { id: "licenses", href: `${vrct_vox_url}/blob/main/NOTICE.md` },
];

// Every picture carries its natural size (width, height), so the page keeps its place before the
// pictures are decoded and nothing below them moves when they arrive (#912).
export const AboutVrct = () => {
    const { t } = useI18n();
    const { currentSoftwareVersion } = useSoftwareVersion();
    return (
        <div className={styles.container}>
            <section className={styles.vrct_vox_section}>
                <img src={astarot_logo} width={1474} height={300} className={styles.vrct_vox_logo} alt="ASTAROT" />
                <p className={styles.vrct_vox_subtitle} lang="en" translate="no">{ASTAROT_SUBTITLE}</p>
                {currentSoftwareVersion.data && (
                    <p className={styles.vrct_vox_version}>{t("config_page.common.version", { version: currentSoftwareVersion.data })}</p>
                )}
                <p className={styles.vrct_vox_text}>{t("config_page.about_vrct.summary")}</p>
                <p className={styles.vrct_vox_text}>{t("config_page.about_vrct.fork_notice")}</p>
                <div className={styles.vrct_vox_links}>
                    {vrct_vox_links.map(link => (
                        <a key={link.id} className={styles.vrct_vox_link} href={link.href} target="_blank" rel="noreferrer">
                            {t(`config_page.about_vrct.links.${link.id}`)}
                        </a>
                    ))}
                </div>
            </section>

            <h2 className={styles.original_heading}>{t("config_page.about_vrct.original_heading")}</h2>
            <p className={styles.vrct_vox_text}>{t("config_page.about_vrct.original_desc")}</p>

            <div className={styles.project_links_and_logo_section}>
                <div className={styles.about_vrct_logo_wrapper}>
                    <img src={vrct_logo_for_about_vrct} width={400} height={107} alt="VRCT" className={styles.about_vrct_logo} />
                </div>
                <div className={styles.project_links_wrapper}>
                    <OpenLinkContainer className={styles.project_link} href_id="project_link_documents" />
                    <OpenLinkContainer className={styles.project_link} href_id="project_link_vrct_github" />
                </div>
            </div>

            {/* In-app VOICEVOX's attribution, shown here as its terms ask (ADR-019, Decision, item 6). */}
            <h2 className={styles.original_heading}>{t("config_page.about_vrct.voicevox_heading")}</h2>
            <p className={styles.vrct_vox_text}>{t("config_page.about_vrct.voicevox")}</p>

            <VrchatDisclaimer />
        </div>
    );
};

// VRChat's trademark notice, in the UI's language only (#1266, decided on 2026-11-28): the same
// notice in two languages took half the page. In a language other than English, the English
// original (from en.yml) is in a fold under it; lang lets screen readers read it as English. A
// language without its own wording shows the English one, with no fold.
const VrchatDisclaimer = () => {
    const { t } = useI18n();
    const { currentUiLanguage } = useAppearance();
    const original = t("config_page.about_vrct.vrchat_disclaimer", { lng: "en" });
    const shown = t("config_page.about_vrct.vrchat_disclaimer");
    if (currentUiLanguage.data === "en" || shown === original) {
        return <p className={styles.vrchat_disclaimer} lang="en">{original}</p>;
    }
    return <div className={styles.vrchat_disclaimer}>
        <p>{shown}</p>
        <Fold size="link" className={styles.vrchat_disclaimer_original} summary={t("config_page.about_vrct.vrchat_disclaimer_original")}>
            <p lang="en">{original}</p>
        </Fold>
    </div>;
};

import project_link_documents from "@images/about_vrct/project_link_documents.png";
import project_link_vrct_github from "@images/about_vrct/project_link_vrct_github.png";

const about_vrct_links = {
    project_link_documents: { img: project_link_documents, size: [188, 35], href: upstream_vrct_document_url },
    project_link_vrct_github: { img: project_link_vrct_github, size: [428, 35], href: "https://github.com/misyaguziya/VRCT" },
};

type OpenLinkContainerProps = {
    className?: string;
    href_id: keyof typeof about_vrct_links;
};

const OpenLinkContainer = ({className, href_id}: OpenLinkContainerProps) => {
    const { t } = useI18n();
    const { currentUiLanguage } = useAppearance();
    const link = about_vrct_links[href_id];
    const href = typeof link.href === "function" ? link.href(currentUiLanguage.data) : link.href;
    const img = link.img;
    return (
        <a aria-label={t(`config_page.about_vrct.image_links.${href_id}`)} className={className} href={href} target="_blank" rel="noreferrer" >
            {/* for adjust size to their parent component's width. Its natural size keeps the place before it is decoded. */}
            <img style={ {height: "100%", width: "100%", "objectFit": "contain" }} src={img} width={link.size[0]} height={link.size[1]} alt="" />
        </a>
    );
};