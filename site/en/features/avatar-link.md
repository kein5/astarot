# Avatar Link

ASTAROT Avatar Link (`io.github.kein5.astarot-avatar-link`) is a Unity package distributed through VRChat Package Manager (VPM) for PC VRChat avatars. It adds status badges and an Expression Menu for workflow phrases to your avatar without editing your existing menu, parameters or animator controller by hand.

Both the package and ASTAROT's avatar link feature are experimental. The package is published under the MIT license on [GitHub](https://github.com/kein5/astarot-avatar-link).

## Add the VPM repository

Add the repository to VRChat Creator Companion (VCC) or ALCOM in either of two ways:

1. Open the [VPM listing](https://kein5.github.io/astarot-avatar-link/) and press "Add to VCC".
2. Or in VCC or ALCOM, open Settings → "Packages" → "Add Repository" and enter the URL below.

```text
https://kein5.github.io/astarot-avatar-link/index.json
```

## Add the package to your avatar project

1. In VCC or ALCOM, open your avatar project's Manage Project view.
2. Add "ASTAROT Avatar Link" from the package list.

VCC installs missing dependencies, including Modular Avatar and NDMF, automatically.

::: details Manual installation without VCC
1. Install the VRChat Avatars SDK, Modular Avatar and NDMF versions listed under [Required versions](#required-versions).
2. Download `io.github.kein5.astarot-avatar-link-<version>.zip` from [Releases](https://github.com/kein5/astarot-avatar-link/releases).
3. Extract the archive into `Packages/io.github.kein5.astarot-avatar-link/` in your Unity project so that `package.json` sits directly inside that folder.
:::

## Add the prefab to your avatar

1. Open your avatar project in Unity.
2. Place `ASTAROT Avatar Link.prefab` as a child of your avatar's root object in the Hierarchy. Drag `ASTAROT Avatar Link.prefab` from `Packages/ASTAROT Avatar Link/Runtime` onto your avatar's root, or press the right mouse button on your avatar (or any of its children) in the Hierarchy and choose "ASTAROT Avatar Link" → "Add to Avatar".
3. Adjust badge placement if needed, then upload your avatar as usual.

You can leave your existing menu, parameters and animator controller as they are. At build time, Modular Avatar adds the parameters, Expression Menu and FX layers, and places the badge anchors on your avatar's bones.

Select the prefab's root to change two settings on the "ASTAROT Avatar Link Badges" component. "Place automatically" (on by default) fits the anchors above the head, on the chest and on the left wrist using your humanoid avatar's bones and view position, and scales the badges to the avatar's height. "Size" multiplies that fitted size. To place the badges by hand, turn off "Place automatically" and move `Above head anchor`, `Chest anchor` and `Left wrist anchor` under `Anchors`.

After you upload the avatar with this prefab for the first time, open VRChat's Action Menu → Options → OSC, turn on OSC, and choose "Reset Config" so VRChat loads the new parameters.

## Set up ASTAROT

ASTAROT sends the heartbeat, TTS playback state and workflow phrases only while a workflow with an enabled, confirmed "Avatar Link" node is applied.

1. Open Settings → "Experimental" and turn on "Link with your avatar's parameters". It is off at first.
2. Leave "Send the app's state" on to display status badges. Leave "Let the avatar's toggles work ASTAROT" on to send phrases from the Expression Menu and use avatar toggles. Keep the default parameter names so they match the prefab.
3. Open your workflow in the route graph ([Inputs and outputs](./io-flow)). If you use the default workflow, press "Edit a copy" first.
4. Press "Add node", choose "Avatar Link" under "Extension", and place it on the graph. The node needs no wires.
5. Turn on the "Avatar Link" node. It starts off, and "Confirm before enabling" asks you to confirm that ASTAROT can send app status to the OSC destination and that your avatar menu can change switches, change languages and send phrases as typed text through the active workflow.
6. To register phrases, select the "Avatar Link" node and enter up to 32 phrases under "Workflow phrases" ("Phrase 1" to "Phrase 32"). Leave unused slots blank.
7. Save the workflow and apply it with "Apply this route" or its switch in the sidebar.

::: warning Re-confirming consent for workflow phrases
Adding phrase sending from the Expression Menu updates the consent for the "Avatar Link" node to version 2. If a saved workflow has an "Avatar Link" node confirmed in an earlier version, or if you duplicate or import a workflow, the node opens turned off and asks you to confirm again before turning back on.
:::

ASTAROT sends parameter values to its configured OSC destination (`127.0.0.1` on port `9000` by default when VRChat runs on your PC). To receive phrases and toggles from VRChat, run VRChat on your PC and turn on "Use OSCQuery" under Settings → "Advanced".

## What you can do

### Status badges

| Badge | Shown while | Parameter |
|---|---|---|
| Translating (blue "文A") | Translation is on | `ASTAROT/Translating` |
| Speaking (pulsing orange speaker) | Text to speech is being heard | `ASTAROT/Speaking` |
| Voice changer (purple mask over a wave) | Voice changer (RVC) is running | `ASTAROT/RVC` |
| TTS playback (teal speech bubble) | Synthesized speech is playing, independently of Speaking (includes `audio.tts` plugins and excludes recorded clips) | `ASTAROT/TTS` |

The custom shader turns the badge row to face each viewer, and each badge stays in the same position in the row. If VRChat's safety settings block custom shaders, VRChat draws the badges with a fallback shader facing the avatar's front.

### Automatic hiding when the heartbeat stops

While the "Avatar Link" node runs, ASTAROT updates `ASTAROT/Alive` (Int) about every 2 seconds. All four badges stay hidden until `ASTAROT/Alive` changes for the first time.

If `ASTAROT/Alive` stops changing for about 10 seconds, for example when ASTAROT stops or closes, all four badges hide automatically. When the heartbeat resumes, the badges appear again without changing your "Show badges" or "Badge position" settings.

### Expression Menu and workflow phrases

The prefab adds an "ASTAROT" submenu to your avatar's Expression Menu.

- "Show badges" shows or hides the entire badge row (on by default, saved with your avatar).
- "Badge position" switches between "Above head" (default), "Chest" and "Left wrist" (saved with your avatar).
- "Phrases" holds 4 pages of 8 buttons (numbers 1 to 32). Pressing a button sends the matching phrase registered in the running workflow's "Avatar Link" node through the workflow as typed text.

Releasing a phrase button returns `ASTAROT/Phrase` to 0 so you can press the same number again. Phrases are stored per workflow and omitted when you export a workflow. You can edit the text in ASTAROT without uploading your avatar again.

## Required versions

Heartbeat (`ASTAROT/Alive`), the TTS playback badge (`ASTAROT/TTS`) and Expression Menu phrases (`ASTAROT/Phrase`) work with ASTAROT 0.11.0 or later and ASTAROT Avatar Link 0.11.0 or later.

::: warning Using an older version of ASTAROT
ASTAROT versions before 0.11.0 do not send `ASTAROT/Alive`. When paired with Avatar Link 0.11.0 or later, none of the badges appear.
:::

### Avatar and Unity requirements

| Requirement | Version or limit |
|---|---|
| VRChat avatar | PC only (Android and iOS are unsupported). Automatic placement requires a humanoid rig. |
| Unity | 2022.3 (tested with 2022.3.22f1) |
| VRChat Avatars SDK | `>=3.10.6` |
| [Modular Avatar](https://modular-avatar.nadena.dev/) | `>=1.18.7 <2.0.0-a` |
| NDMF | `>=1.14.8 <2.0.0-a` |
| Synced parameters | 21 bits (`ASTAROT/Phrase` is local only) |

## Parameter details

See [Avatar parameters](./avatar-parameters) for the full parameter list, custom parameter names, the Talk AI proxy badge (`ASTAROT/Proxy`), avatar toggles for switches and languages, and OSC troubleshooting.
