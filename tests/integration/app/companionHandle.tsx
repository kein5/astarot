// The tray companion's hexagram, out at an edge, in a page the size of its window, for the layout
// test (hexagramLayout.spec.ts, #1500). The app's shell says where the hexagram is and how the
// switches are (src-tauri/src/companion.rs); here a stand-in bridge says it from the address:
// ?edge= (right, left, top, bottom), ?width= and ?height= (the window, CSS px), ?lang=, and
// ?blocked=1 for every switch needing setup, whose label says the most.
import { createRoot } from "react-dom/client";
import i18n from "../../../locales/config";
import { CompanionHandle } from "../../../src-ui/views/companion_handle/CompanionHandle";
import type { CompanionBridge } from "../../../src-ui/logics/companion/bridge";
import type { CompanionStatus } from "../../../src-ui/logics/companion/status";

const params = new URLSearchParams(location.search);
const language = params.get("lang") === "ja" ? "ja" : "en";
const edge = params.get("edge") ?? "right";
const width = Number(params.get("width")), height = Number(params.get("height"));
// The centre is on the window's side at the edge, halfway along it.
const centre: Record<string, [number, number]> = { right: [width, height / 2], left: [0, height / 2], top: [width / 2, 0], bottom: [width / 2, height] };
const [x, y] = centre[edge] ?? centre.right;
const switchOf = { on: false, pending: false, blocked: params.get("blocked") === "1" };
const status = {
    ready: true, language, edge, monitor: "", hinted: true, theme: null, phrases: [],
    menu: { start: "-", stop: "-", panel: "-", main: "-", settings: "-", quit: "-", monitor: "-", primary: "-", display: "-", missing: "-" },
    mic: switchOf, translation: switchOf, tts: switchOf, rvc: switchOf, listening: switchOf, ocr: switchOf,
} as unknown as CompanionStatus;
const nothing = async () => undefined;
const bridge: CompanionBridge = {
    status: async () => status,
    layout: async () => ({ out: true, edge, x, y, width, height, leaving: false }),
    request: nothing, hide: nothing, togglePanel: nothing, retracted: nothing,
    onLayout: async () => () => {}, onChanged: async () => () => {}, onOpened: async () => () => {},
};

const root = document.getElementById("root");
void i18n.changeLanguage(language).then(() => { if (root) createRoot(root).render(<CompanionHandle bridge={bridge} />); });
