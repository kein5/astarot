import { defineConfig } from "vitest/config";
import { harnessModules } from "./src-ui/logics/test/harnessModules.ts";

// UI tests (src-ui, and Segal's in packages/segal). A config of its own keeps the app's Vite plugins
// (SVG, YAML, vanilla-extract) out of the test run: the tests read sources as text or load them
// through src-ui/logics/test/hookHarness.ts, and the rest run in plain Node.
export default defineConfig({
    // Sources that tests load with loadModule are built by Vite (src-ui/logics/test/harnessModules.ts),
    // so coverage and mutation testing see them.
    plugins: [harnessModules()],
    // JSX builds as the loaders built it before (Babel's automatic runtime): react/jsx-runtime,
    // without the development build's extra arguments.
    oxc: { jsx: { runtime: "automatic", development: false } },
    test: {
        // The i18n gate (tools/i18n_gate) checks the UI's text and the writing gate
        // (tools/writing_gate) the documents'; their own tests run here as well.
        include: [
            "src-ui/**/*.test.{js,mjs,ts}",
            "packages/segal/src/**/*.test.ts",
            "tools/i18n_gate/**/*.test.mjs",
            "tools/writing_gate/**/*.test.mjs",
        ],
        environment: "node",
        setupFiles: ["src-ui/logics/test/vitestSetup.ts"],
        // Spies (vi.spyOn) go back to the real functions before each test, as node:test's
        // context.mock did after each one.
        restoreMocks: true,
        // Windows CI runners have taken well over Vitest's default 5 s to start a cold test.
        testTimeout: 30_000,
        hookTimeout: 30_000,
        coverage: {
            provider: "v8",
            include: ["src-ui/**/*.{js,jsx,ts,tsx}", "packages/segal/src/**/*.{ts,tsx}"],
            // Styles (vanilla-extract) are left out, as mutator.config.mjs leaves them out of
            // mutation testing: the tests read their class names, they do not run them. So is the
            // component catalog (Storybook's stories), which is looked at, not tested.
            exclude: [
                "src-ui/**/*.test.*",
                "packages/segal/src/**/*.test.*",
                "src-ui/logics/test/**",
                "src-ui/**/*.d.ts",
                "src-ui/**/*.css.ts",
                "packages/segal/src/**/*.css.ts",
                "src-ui/views/kit_catalog/**",
            ],
            reporter: ["text-summary", "json-summary", "html"],
            reportsDirectory: "build/coverage/ui",
        },
    },
});
