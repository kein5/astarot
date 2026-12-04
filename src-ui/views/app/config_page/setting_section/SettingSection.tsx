import { useRef, useLayoutEffect, useEffect } from "react";

import * as styles from "./SettingSection.css.ts";
import { SettingBox } from "./setting_box/SettingBox";
import { uiRefs, useStore_SelectedConfigTabId } from "@store";
import { useSettingBoxScrollPosition } from "@logics_configs";
export const SettingSection = () => {
    const { currentSelectedConfigTabId } = useStore_SelectedConfigTabId();
    const { resetScrollPosition } = useSettingBoxScrollPosition();
    const scrollContainerRef = useRef<HTMLDivElement>(null);

    useLayoutEffect(() => {
        uiRefs.setting_box_scroll_container = scrollContainerRef;
    }, []);

    useEffect(() => {
        resetScrollPosition();
    }, [currentSelectedConfigTabId.data]);

    return (
        <div ref={scrollContainerRef} className={styles.scroll_container}>
            <div className={styles.container}>
                <SettingBox />
            </div>
        </div>
    );
};