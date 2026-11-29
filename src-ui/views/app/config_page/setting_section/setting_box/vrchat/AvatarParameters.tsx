import { useI18n } from "@useI18n";
import { useOthers, useSaveButtonLogic } from "@logics_configs";
import { SectionLabelComponent } from "../_components";
import { EntryWithSaveButtonContainer, SwitchContainer } from "../_templates/Templates";
import {
    AVATAR_PARAMETER_GROUPS, AVATAR_PARAMETER_MAX_CHARS, avatarParameterNameProblem, avatarParameters,
    type AvatarParameterPart, type AvatarParameterSwitch,
} from "../../../../../../logics/avatarParameters/avatarParameters.ts";

const KEY = "config_page.vrchat.avatar_parameters";

// The avatar link (#382): the user's own avatar in VRChat hears whether text to speech is heard
// and with which emotion, whether translation and the voice changer are on, and its menu's buttons
// work the app. It needs parameters in the avatar for it, so it starts off; each part has its own
// switch, and each parameter its name, which matches the avatar's.
export const AvatarParametersContainer = () => {
    const { t } = useI18n();
    const { currentAvatarParameters, setAvatarParameters } = useOthers();
    const settings = avatarParameters(currentAvatarParameters.data);
    const state = currentAvatarParameters.state;
    const toggle = (name: AvatarParameterSwitch) => () => { void setAvatarParameters({ [name]: !settings[name] }); };
    return (
        <div>
            <SectionLabelComponent sub label={t(`${KEY}.label`)} />
            <SwitchContainer setting_id="avatar_parameters" label={t(`${KEY}.enabled.label`)}
                lead={t(`${KEY}.enabled.lead`)} desc={t(`${KEY}.enabled.desc`)}
                variable={{ state, data: settings.enabled }} toggleFunction={toggle("enabled")} />
            {settings.enabled && (["speech", "state", "controls"] as const).map(part => <div key={part} data-avatar-part={part}>
                <SwitchContainer setting_id={`avatar_parameters_${part}`} label={t(`${KEY}.${part}.label`)} desc={t(`${KEY}.${part}.desc`)}
                    variable={{ state, data: settings[part] }} toggleFunction={toggle(part)} />
                {settings[part] && AVATAR_PARAMETER_GROUPS[part].map(name => <AvatarParameterName key={name} part={name} />)}
            </div>)}
        </div>
    );
};

const entryValue = (value: unknown) => typeof value === "string" ? value : "";

// One parameter's name, saved by itself (#1111). Empty turns that part off.
const AvatarParameterName = ({ part }: { part: AvatarParameterPart }) => {
    const { t } = useI18n();
    const { currentAvatarParameters, setAvatarParameters } = useOthers();
    const name = avatarParameters(currentAvatarParameters.data).names[part];
    // The core answers a set with the whole setting; this field holds its own name.
    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error, saveState } = useSaveButtonLogic({
        variable: name,
        setFunction: async value => {
            const response = await setAvatarParameters({ names: { [part]: typeof value === "string" ? value : "" } });
            return typeof response === "object" && response !== null && response.status === 200
                ? { ...response, result: avatarParameters(response.result).names[part] } : response;
        },
        endpoint: "/set/data/avatar_parameters",
        validate: value => {
            const problem = avatarParameterNameProblem(value);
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
