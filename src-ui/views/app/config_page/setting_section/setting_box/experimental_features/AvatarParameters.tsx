import { useI18n } from "@useI18n";
import type { WriteOptions } from "../../../../../../logics/common/ipcClient.ts";
import { useOthers, useSaveButtonLogic } from "@logics_configs";
import { EntryWithSaveButtonContainer, SwitchContainer } from "../_templates/Templates";
import {
    AVATAR_PARAMETER_GROUPS, AVATAR_PARAMETER_MAX_CHARS, AVATAR_PARAMETER_PARTS, AVATAR_PARAMETER_SWITCHES, avatarParameterNameProblem, avatarParameters,
    type AvatarParameterPart, type AvatarParameterSwitch,
} from "../../../../../../logics/avatarParameters/avatarParameters.ts";

const KEY = "config_page.experimental_features.items.avatar_parameters";

// The avatar link's settings (#382), under its switch on the experimental features page while it
// is on: each part's switch (the app's state, the avatar's toggles) and, while a part is
// on, the name of each of its parameters, which matches the avatar's.
export const AvatarParametersSettings = () => {
    const { t } = useI18n();
    const { currentAvatarParameters, setAvatarParameters } = useOthers();
    const settings = avatarParameters(currentAvatarParameters.data);
    const state = currentAvatarParameters.state;
    const toggle = (name: AvatarParameterSwitch) => () => { void setAvatarParameters({ [name]: !settings[name] }); };
    return (
        <div data-avatar-parameters="">
            {AVATAR_PARAMETER_SWITCHES.map(part => <div key={part} data-avatar-part={part}>
                <SwitchContainer setting_id={`experimental_features.avatar_parameters.${part}`} label={t(`${KEY}.${part}.label`)}
                    desc={t(`${KEY}.${part}.desc`)} variable={{ state, data: settings[part] }} toggleFunction={toggle(part)} />
                {settings[part] && AVATAR_PARAMETER_GROUPS[part].map(name => <AvatarParameterName key={name} part={name} />)}
            </div>)}
        </div>
    );
};

const entryValue = (value: unknown) => typeof value === "string" ? value : "";

// One parameter's name, saved by itself (#1111). Empty turns that value off.
const AvatarParameterName = ({ part }: { part: AvatarParameterPart }) => {
    const { t } = useI18n();
    const { currentAvatarParameters, setAvatarParameters } = useOthers();
    const { names } = avatarParameters(currentAvatarParameters.data);
    const name = names[part];
    const others = AVATAR_PARAMETER_PARTS.filter(other => other !== part).map(other => names[other]);
    // The core answers a set with the whole setting; this field holds its own name. The write the
    // field gives goes on with the set, so the field alone says a refusal (#1328).
    const saveOwn = async (value: unknown, write: WriteOptions) => {
        const response = await setAvatarParameters({ names: { [part]: typeof value === "string" ? value : "" } }, write);
        return typeof response === "object" && response !== null && response.status === 200
            ? { ...response, result: avatarParameters(response.result).names[part] } : response;
    };
    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error, saveState } = useSaveButtonLogic({
        variable: name,
        setFunction: (value: unknown, write: WriteOptions) => saveOwn(value, write),
        validate: value => {
            const problem = avatarParameterNameProblem(value, others);
            return problem ? t(`${KEY}.errors.${problem}`, { max: AVATAR_PARAMETER_MAX_CHARS }) : null;
        },
    });
    return (
        <EntryWithSaveButtonContainer
            setting_id={`avatar_parameter_${part}`}
            label={t(`${KEY}.names.${part}.label`)}
            desc={t(`${KEY}.names.${part}.desc`)}
            width="100%"
            variable={entryValue(variable)}
            onChangeFunction={onChangeFunction}
            saveFunction={saveFunction}
            leaveFunction={leaveFunction}
            onRevert={revert}
            error={error}
            state={saveState === "saving" ? "pending" : undefined}
        />
    );
};
