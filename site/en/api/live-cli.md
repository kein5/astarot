# Live CLI reference

Use `astarot-cli` to inspect or control ASTAROT from a script running under the same OS account. These commands and JSON fields follow the [ASTAROT 0.12.0 CLI protocol](https://github.com/kein5/astarot/blob/v0.12.0/docs/spec/cli-protocol.md).

## Read the current state

In Settings → "Advanced" → "Live CLI control", turn on "Allow live CLI connections". Leave all other permissions off for this example. Keep the app open and run the [bundled CLI](../features/cli) from your terminal.

```sh
astarot-cli --mode live --json live status
astarot-cli --mode live --json plan list
astarot-cli --mode live --json plan show id:0
```

Check `data.canSwitchNow` in the first response. The second lists workflow IDs and revisions. The third returns the default workflow in `data.document`.

Prefix each command below with `astarot-cli --mode live --json`, except for MCP. Omitting `--mode live` selects file mode. A failed live connection never switches to file mode.

## Status and controls

| Command | Effect and permission |
| --- | --- |
| `live status` | Read active features, readiness, permissions and voice output state. |
| `live watch` | Stream one JSON event per line. Read `live status` again after a gap in `data.seq` or a reconnect. |
| `live start FEATURE` | Start one feature. Check `data.active` and `data.changed`. See the permissions below. |
| `live voice mute` | Mute output only. Requires permission to mute. |
| `live voice unmute --expected-observation TOKEN` | Requires separate permission to unmute and the latest `data.voice.observationToken` from `live status`. |

`translation`, `listening` and `ocr` share one start permission. `mic` needs microphone permission. `tts` and `rvc` need voice output permission. Microphone-based voice conversion needs both.

**Unmuting can undo a mute the user set.** If the token expires, check the current state with the user before retrying. Only the user can stop features or grant consent in the app. See [live CLI setup](../guide/live-cli) for each switch.

### Local MCP tools

Configure your MCP client to launch `astarot-cli --mode live live mcp` without `--json`. The client uses standard input and output. Both tools take no arguments.

`astarot_pipeline_activity` reports active features. `astarot_pipeline_readiness` checks startup conditions without starting anything. Each returns five booleans (`tts`, `rvc`, `asrMic`, `asrListening`, `translation`).

## Workflows

For `PLAN` use `id:0` for the default workflow, an ID such as `id:2` or a unique name such as `name:Alpha`. Brackets mark optional arguments. Use the ID and revision from `plan list` before making changes.

| Command | Result |
| --- | --- |
| `plan list` | List workflows in order. |
| `plan show PLAN` | Read the workflow document and revision. |
| `plan validate PLAN` | Check a workflow. Use `file:PATH` in place of `PLAN` to check a file. |
| `plan save PLAN --preset FILE.json` | Export a preset to a new file. |
| `plan save PLAN --name NAME` | Save a copy under a new name. |
| `plan apply --preset FILE.json [--name NAME]` | Import a preset as a saved workflow. |
| `plan apply PLAN [--expected-rev N]` | Switch while idle. Requires switching permission. Leaves inputs stopped. |
| `plan rm ID --expected-rev REV --confirm-name NAME` | Delete by ID, revision and exact name. Preview with `--dry-run`. |
| `plan undo-delete --token TOKEN` | Restore the last CLI deletion using `data.undoToken`. |
| `plan reorder ID ... --expected-order ID,...` | Pass all saved IDs in the new order, then the old order separated by commas. Exclude ID 0 from both. |

Copying, importing, deleting, restoring, reordering and editing require workflow write permission. Switching has its own permission. For example, preview a copy without saving it.

```sh
astarot-cli --mode live --json --dry-run plan save id:0 --name Preview
```

## Graphs

Read port names before connecting nodes. For graph edits, use `--expected-rev N` to reject stale changes and `--dry-run` to preview the result.

| Command | Result |
| --- | --- |
| `graph json PLAN [--with-ports]` | Read nodes and edges. Add port definitions with `--with-ports`. |
| `graph validate PLAN` | Validate a workflow. Replace `PLAN` with `-` to read graph JSON from standard input. |
| `graph add PLAN KIND [--xy X,Y] [--name NAME]` | Add a node and return its ID. |
| `graph dup PLAN NODE [--offset DX,DY]` | Duplicate a node without copying consent. |
| `graph rm PLAN NODE [--splice]` | Remove a node. `--splice` tries to reconnect its neighbors. |
| `graph connect PLAN FROM:PORT TO:PORT` | Add a wire or replace the wire on a single-input port. |
| `graph disconnect PLAN FROM:PORT TO:PORT` | Remove the specified wire. |
| `graph node enable PLAN NODE` | Enable a node that meets its consent requirements. |
| `graph node disable PLAN NODE` | Disable the node. |
| `graph node set PLAN NODE KEY=VALUE ...` | Set node overrides. |
| `graph node clear PLAN NODE` | Revert to common settings. |
| `graph node rename PLAN NODE NAME` | Set the display name. |
| `graph node mv PLAN NODE X Y` | Move the node to the given coordinates. |
| `graph set PLAN KEY=VALUE ...` | Change workflow settings such as `plan.name`. |
| `graph batch PLAN -` | Read a JSON array of operations from standard input. If any step fails, save nothing. |

## JSON and exit codes

Check `schema` for `astarot-cli-2`. On success (`0`), `ok` is true and the response includes `data` and `warnings`.

On failure, branch on `error.code`. The message language can change with `--lang en` or `--lang ja`.

| Exit | What to check |
| --- | --- |
| `2` | Check arguments with `astarot-cli --help`. |
| `3` | Check the target, validation errors and required consent. |
| `4` | Refresh the revision or resolve unsaved edits (`EditorDirty`). |
| `5` | Check connectivity, protocol, permissions and active features (`WorkflowBusy`). |
| `6` | Check for a timeout, file lock or I/O error. |
