# Use the live CLI

**ASTAROT rejects live CLI connections by default.** You can allow `astarot-cli` to control the running app from a terminal or script on the same PC.

## Connect and check the status

1. In ASTAROT, open Settings → "Advanced" → "Live CLI control".
2. Turn on "Allow live CLI connections". Leave the other switches off for read-only access.
3. Keep ASTAROT open. In a terminal, run the following commands to check the app's status and list your workflows.

```sh
astarot-cli --mode live --json live status
astarot-cli --mode live --json plan list
```

If your terminal cannot find `astarot-cli`, see [where the CLI is installed](../features/cli). Keep `--mode live` in each command. Without it, the CLI uses file mode.

Look for `"ok": true` in the result. If you see `LiveUnavailable`, check that the app is running and accepts connections.

To follow changes as they happen, run this command in a separate terminal. It prints one JSON event per line. Press Ctrl+C to stop watching.

```sh
astarot-cli --mode live --json live watch
```

## Check activity from a local MCP client

Use the [protocol 2 CLI](../features/cli) and configure the client to run `astarot-cli --mode live live mcp`. Use `astarot_pipeline_activity` to check what is running and `astarot_pipeline_readiness` to check what is ready.

## Save and switch workflows

Turn on "Allow workflow editing and deletion" to save a copy of the default workflow as "Alpha".

```sh
astarot-cli --mode live --json plan save default --name Alpha
```

To switch to a saved workflow, turn on "Allow idle workflow switching". Replace `1` with the workflow's `id` from `plan list`. Switching alone starts neither the microphone nor listening.

```sh
astarot-cli --mode live --json plan apply id:1
```

If the switch fails, check `error.code` in the result.

- `WorkflowBusy` (exit code 5) means ASTAROT kept the current route active. Stop running features in the app and wait for recording and file saving to finish.
- `EditorDirty` (exit code 4) means you have unsaved edits to the target workflow. Save them in the app before trying again.

## Start a feature

Turn on "Allow starting translation, listening, and chat reading" to start translation.

```sh
astarot-cli --mode live --json live start translation
```

The same switch covers `listening` and `ocr`. Microphone input (`mic`) and voice output (`tts` and `rvc`) have separate permissions. Voice conversion that uses the microphone needs both.

Give consent in the app for VRChat chatbox messages, Talk AI, and plugins. The CLI cannot grant consent, stop running features, or quit ASTAROT.

## Mute and unmute voice output

Turn on "Allow muting voice output" to mute output while keeping inputs running.

```sh
astarot-cli --mode live --json live voice mute
```

::: warning Before you allow unmuting
With "Allow unmuting voice output" on, an external tool can undo a mute you set yourself. Others may hear your voice.
:::

To unmute, run `live status` again. Replace `TOKEN` with the latest value of `data.voice.observationToken`. If the value has changed, ASTAROT rejects the request. Check the status again before deciding whether to retry.

```sh
astarot-cli --mode live --json live status
astarot-cli --mode live --json live voice unmute --expected-observation "TOKEN"
```

When you finish, turn off "Allow live CLI connections" to stop accepting commands immediately.
