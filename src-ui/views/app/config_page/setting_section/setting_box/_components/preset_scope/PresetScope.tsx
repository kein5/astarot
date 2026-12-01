import type { ReactNode } from "react";
import { useI18n } from "@useI18n";
import { Fold } from "../fold/Fold";
import { SetupSection } from "../setup_section/SetupSection";
import { FormRow } from "../form_row/FormRow";
import { Button } from "../../../../../../kit/index.ts";
import { revealSetting } from "../../../../../../../logics/configs/revealSetting.ts";

// The parts of a page the usage presets change (#1571; 3.2 and 3.4 of
// docs/design/information-architecture/usage-presets-review-2026-11-30.md). A part out of scope is
// closed behind a fold that names it, never removed, so the settings search still opens the fold on
// its way to a setting inside (revealSetting.ts). A page draws a part in one of these only while it
// is out of scope, and as it was otherwise. None of them changes a setting.

// A few rows: a link-size fold, 「マイク（選んだ用途では使いません）」.
export const OutOfScope = ({ name, children }: { name: string; children?: ReactNode }) => {
    const { t } = useI18n();
    return <Fold size="link" data-out-of-scope summary={t("config_page.common.out_of_scope", { name })}>{children}</Fold>;
};

// A part of a page: a bar, as a setup section is, with what it is and a readout.
export const OutOfScopeSection = ({ title, status, children }: { title: string; status: string; children?: ReactNode }) =>
    <div data-out-of-scope><SetupSection title={title} status={status}>{children}</SetupSection></div>;

// A row a purpose brings into sight for a setting set elsewhere on the same page: what it is, and a
// button that opens the folds around the setting and moves the focus there.
export const ScopeRevealRow = ({ label, description, target, action }: { label: string; description: string; target: string; action: string }) =>
    <FormRow group label={label} description={description} fold={false}>
        <Button data-scope-reveal={target} onClick={() => revealSetting({ setting_id: target })}>{action}</Button>
    </FormRow>;
