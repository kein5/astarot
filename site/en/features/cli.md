# Command-line control (CLI)

`astarot-cli` edits saved workflows offline (`--mode file`) and, when you opt in, controls a running ASTAROT app over local OS-native IPC (`--mode live`). Live control starts off.

## Where `astarot-cli` is installed

`astarot-cli` ships alongside the desktop app:

- **Windows**: `astarot-cli.exe` in the installation folder beside `astarot.exe`.
- **Linux `tar.gz`, `deb`, and `rpm`**: `astarot-cli` beside the app binary (for `deb` and `rpm`, `/opt/astarot/astarot-cli`).
- **Linux AppImage**: pass `--cli` as the first argument to the AppImage:

```sh
./ASTAROT.AppImage --cli --mode live live status --json
```

When `--cli` is the first argument, the AppImage strips only that flag and forwards the remaining arguments, working directory, standard input/output, and exit code directly to `astarot-cli`. Without `--cli`, the AppImage starts the desktop window as usual.

## Two modes

- **File mode (`--mode file`, default)**: edits saved workflows directly in the settings folder without connecting to a running app.
- **Live mode (`--mode live`)**: connects to the running ASTAROT app on your PC. Live mode never falls back to file mode automatically.

## Turn on live control

Live control is off by default. While it is off, ASTAROT opens no socket or pipe.

1. Open Settings → "Advanced" → "Live CLI control".
2. Turn on "Allow live CLI connections". With only this switch on, `astarot-cli --mode live` can inspect status and workflows in read-only mode.
3. Turn on only the extra permissions you want:
   - **Workflow editing and deletion**: create, edit, save, reorder, delete, and undo the last CLI deletion.
   - **Idle workflow switching**: switch workflows with `plan apply` only while all features are stopped and the editor has no unsaved edits.
   - **Starting features**: three separate switches for passive features (translation, listening, chat reading), microphone input, and voice output (text to speech and voice conversion). External tools can never stop running features or quit the app.
   - **Voice output mute and unmute**: two separate switches for muting and unmuting ASTAROT's own voice output.

::: warning Unmuting voice output from an external tool
Even after you mute output yourself, an external tool can unmute it and let others hear your voice. Turn on "Allow unmuting voice output" only when you intend to allow external tools to unmute output.
:::

### Enable for one launch only

Starting the desktop app with `--enable-live-cli` turns on live connections for that launch only without saving the change to settings. Individual permissions stay limited to what was already turned on in settings at startup. Turning off "Allow live CLI connections" in Settings ends the connection immediately.

## Common commands

```sh
# Inspect live status and current voice observation token
astarot-cli --mode live --json live status

# Stream live events as newline-delimited JSON
astarot-cli --mode live --json live watch

# Add a node to the workflow graph
astarot-cli --mode live --json graph add 1 core.translate --xy 240,120

# Switch to a saved workflow while idle
astarot-cli --mode live --json plan apply 1

# Delete with 3-field confirmation (ID, revision, exact name) and undo
astarot-cli --mode live --json plan rm 2 --expected-rev 1 --confirm-name "My workflow"
astarot-cli --mode live --json plan undo-delete --token <TOKEN>

# Start a feature, mute output, or unmute with the latest observation token
astarot-cli --mode live --json live start translation
astarot-cli --mode live --json live voice mute
astarot-cli --mode live --json live voice unmute --expected-observation <TOKEN>
```

## Language and scripts

ASTAROT 0.12.0 saves workflows as Schema 4. The graph JSON you edit with the CLI stays at Schema 3. See [Before you update](../guide/install#before-update) for older files.

Update live clients to protocol 2. Protocol 1 returns `ProtocolMismatch` (exit code 5). Check scripts that read workflow, plan, readiness or voice results. The data for `live start` contains `feature`, `active` and `changed`.

- Pass `--lang en` or `--lang ja` to choose the language of help text and error messages. When omitted in live mode, `astarot-cli` follows the running app's UI language.
- Pass `--json` for scripts. Commands that support this option print one JSON object (`"schema": "astarot-cli-2"` with `"warnings": [...]` on success), and `live watch --json` prints one enveloped JSON event per line. `schema`, `error.code`, enum values in `data`, and exit codes stay in fixed English regardless of `--lang`.
- Exit codes: `0` success, `2` invalid arguments, `3` missing target or validation/policy refusal, `4` conflict or unsaved edits in the app, `5` live unavailable, disabled, denied, or busy, `6` timeout or I/O error.

## Moving from experimental `astarot-graph`

`astarot-cli` replaces the experimental developer command `astarot-graph`. The graph editor accepts Schema 3 graph JSON and rejects legacy projection JSON. Export the saved workflow again with `astarot-cli graph json <PLAN>` to update existing scripts.
