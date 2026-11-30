// What the UI declares once and derives its lists from: the main switches, the pages of the settings,
// the speech servers' profiles and the runtimes (#1333), and the settings the settings search finds
// (#1336). Each file says which parts read it, and which lists of the core it is held equal to
// (catalog.test.ts, settings.test.ts). The kinds of model are not here: the core sends them with
// the catalog (#1579, logics/voice/modelCatalog.ts).
export * from "./features.ts";
export * from "./settingsPages.ts";
export * from "./speechServers.ts";
export * from "./runtimes.ts";
export * from "./settings.ts";
