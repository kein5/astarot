// What the UI declares once and derives its lists from: the main switches, the pages of the settings
// and the kinds of model with their runtimes (#1333), and the settings the settings search finds
// (#1336). Each file says which parts read it, and which lists of the core it is held equal to
// (catalog.test.ts, settings.test.ts).
export * from "./features.ts";
export * from "./settingsPages.ts";
export * from "./modelKinds.ts";
export * from "./settings.ts";
