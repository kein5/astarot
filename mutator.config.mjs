// Mutation testing for the UI (Issue #550). Run with `npm run test:mutation`; how to read and
// re-run the results is in docs/development.md ("UIのミューテーションテスト").
//
// mutator instruments sources in Vite's transform. Tests import the pure logic directly, and the
// sources they load with loadModule (src-ui/logics/test/hookHarness.ts: hooks, Tauri bridges and
// components) go through Vite too (src-ui/logics/test/harnessModules.ts), so every source the tests
// run can be mutated. Styles and the tests' own files are left out. A source that no test runs
// shows its mutants as NoCoverage: the score counts them, so it says what the tests leave
// untouched as well.
export default {
    runner: "vitest",
    vitestConfig: "vitest.mutator.config.js",
    // Segal, the UI's kit (packages/segal), is tested with the UI.
    include: ["src-ui/logics/**/*.{ts,tsx}", "src-ui/views/**/*.{ts,tsx}", "packages/segal/src/**/*.{ts,tsx}"],
    // The same files as the coverage's exclude in vitest.config.js.
    exclude: [
        "src-ui/**/*.test.*",
        "packages/segal/src/**/*.test.*",
        "src-ui/**/*.d.ts",
        // Styles (vanilla-extract): class names and values, which the tests read as names. The
        // style functions that only .css.ts files call go with them.
        "src-ui/**/*.css.ts",
        "packages/segal/src/**/*.css.ts",
        "src-ui/views/common_css/mixins.ts",
        // The tests' harness and data.
        "src-ui/logics/test/**",
        "src-ui/logics/_test_data.ts",
        // The component catalog (Storybook's stories, npm run dev:catalog) and the kit's sample
        // page (kit-lab.html): looked at, not tested.
        "src-ui/views/kit_catalog/**",
        "src-ui/views/kit_lab/**",
        // Icon components that take no decision: a fixed drawing, like the .svg images.
        "src-ui/views/vr/VrLauncherIcons.tsx",
    ],
};
