// What the UI declares once and derives its lists from (#1333): the main switches, the pages of the
// settings and the kinds of model with their runtimes. Each file says which parts read it and which
// lists of the core it is held equal to (catalog.test.ts).
export * from "./features.ts";
export * from "./settingsPages.ts";
export * from "./modelKinds.ts";
