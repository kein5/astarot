---
name: testing
description: Where the tests outside the native UI go, what a test must not touch, flaky tests, and running cargo-mutants on changed code and at milestones.
---

# Writing and running tests

See [the development guide](../../docs/development.md) for check scopes and Rust mutation testing.

## 1. Where the tests outside the native UI go

A screen's tests are beside its code in `native/ui`, and those that go from a screen through the core are in `native/app/tests`. The other places:

| What you want to check | Layer and location | Scope to run |
|---|---|---|
| Translation and prose checks | `tools/text-gates/src/tests.rs` and `tools/text-gates/tests/cli.rs` | `cargo test --locked -p text-gates` |
| Desktop overlays and the platform boundary | Mock Wayland/X11 socket tests on Linux (`native/overlay`) and Win32 window tests on Windows (`native/overlay`, `native/app`) | `rust` |
| Behavior of the core (settings, audio routes, stop and mute) | The integration tests in `native/core/tests`. Use the fake `Services` (`native/core/tests/common`) | `rust` |
| Promises that must not change | Write the test beside the code that keeps the promise, name it in the promise's row in `docs/spec/contracts.md`, and name the contract in a comment above the test (`// CT-21 (docs/spec/contracts.md): ...`) | The layer the test is in |
| The release package, model downloads, audio contracts | pytest (`tests/voice/`, `tests/voice/pytest.ini`) | `voice` |
| Development tools (`tools/`) | unittest (`tests/devtools/`, the standard library only) | `tooling` |
| Starting in the form of the release package, VR, VRChat | Acceptance tests on a real machine (`tests/platform/`, `tools/native_acceptance.py`). Most are skipped in CI | The e2e skill |

- Do not check the core's behavior with UI tests alone. Write the core's promises in the core's tests, and let the UI tests check what the UI is responsible for.
- Check VR handling with the fake SteamVR (`runtime::fake::FakeVr` in `native/vr-overlay`).
- Even when the tests in `tests/platform/` are skipped in CI, `tests/devtools/test_platform_imports.py` finds broken imports in them. If you delete or rename a helper, fix the tests that call it in the same pull request.

## 2. Write the test

- **Finish what is pending before you check that something does not happen.** To check that no second message or late answer comes, first wait until everything that was started has ended (the stand-in's count of requests, the state the core reports), then compare. If the check needs time to pass, advance a fake clock instead of sleeping.
- **Pass the time in.** Write code that depends on the time so that the time can be passed in from outside, and advance it from the test.
- **Use nothing external.** Do not use external services, a real microphone, inference models or the GPU in tests. Replace external services with fakes (the core's fake `Services`), and check what reached them. `check` does not start the microphone, speech output or GPU inference.

## 3. When a test flakes

- Check a test you suspect of flaking by running it many times in a row with a workflow on a temporary branch (the record in #861). Do not merge the temporary branch.
- CI does not retry failed tests (#1028). Do not hide a flaky test by adding retries. The weekly count of CI failures lists each flaky test with an owner and a deadline. By the deadline, fix the test or quarantine it, and record which in `tools/flaky_tests.toml` ("Flaky tests" in the development guide). A failure you triage on a pull request goes in issue #1073 by the steps of the ci-triage skill.

## 4. Run mutation testing (#550)

Mutation testing puts small changes into the source and checks whether any test fails. It does not run in CI; you run it by hand.

- In a pull request that changes the `src/` of a Rust crate, running `mise run mutation:changed` is recommended, not required. If you run it, write the number of missed mutants, and whether you read each one, under "Verification" in the description.
- Before a stable release, run the whole list of main Rust crates. Do not run it for betas. The list, its commands and the decisions are in ["When to run mutation testing"](../../docs/development.md#when-to-run-mutation-testing).
- For each mutant that is left, read the code and decide whether a test is missing or the mutant is equivalent, that is, no input changes the result. Record the reason for treating a mutant as equivalent.
- Comment the results on #550, with the target range, the conditions (version, parallelism, hardware) and the kinds of tests that ran, and do not present the score as a guarantee of quality. In a repository document, only the score behind the README's shield goes in (`docs/testing/badges/mutation-rust.json` and the table of `docs/testing/overview.md`). Add the week-by-week counts of flaky tests that `python3 tools/flaky_tests.py --trend` prints.

The options that are easy to get wrong (`-j` with `CARGO_TARGET_DIR`, `--in-place` for `native/core`, and paths from the workspace root, since a crate-relative one matches 0 mutants without failing) are in ["Rust coverage and mutation testing"](../../docs/development.md#rust-coverage-and-mutation-testing).
