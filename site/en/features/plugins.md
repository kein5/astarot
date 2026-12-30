# Plugins

You can add external programs installed on your PC as nodes in a workflow to extend audio, text, screen-region and resident automation processing. No plugins are included or turned on by default; ASTAROT copies and runs a plugin only after you review its details and allow it.

## What plugins can do

A registered plugin declares which node types and capabilities it adds to the workflow graph.

### Node types and capabilities

| Category | Node types | What they do |
|---|---|---|
| Text processing | Text transform (`text.final`), output-only sink (`text.sink`), external text input (`text.input`) | Transform finalized text before or after translation, archive text to files or feed receiver-side text into captions and logs (external text input is never sent directly to VRChat chat or voice) |
| Audio processing | Speech synthesis (`audio.tts`), post-speech effects (`audio.post`), live microphone effects (`audio.mic`), audio AI (`audio.recognize`, `audio.convert`) | Generate speech from approved final text, process synthesized audio or live microphone audio, or run external speech recognition and voice conversion workers |
| Screen region | Window region (`screen.region`) | Capture text from a user-selected window region on each explicit start; output stays on the receiver side |
| Resident automation | Event source (`event.source`), event sink (`event.sink`), resident process and safe actions | Stay running while the workflow is active, react to or emit workflow state events, and expose quick action buttons in the Control Panel, System Tray and (where marked) the VR overlay menu |

### Execution limits and isolation

- Up to 4 plugins can be connected in series on a single path. For text plugins, each stage has a 2-second timeout and a chain shares a 6-second cumulative timeout.
- If a plugin fails, times out or returns invalid output, only that plugin's branch stops until you apply the workflow again. Other branches and ASTAROT keep running.
- A plugin can declare non-secret settings (text, numbers, switches and dropdowns) that appear in the node detail panel. App common settings and API keys are never passed to plugins.
- Memory and CPU usage of external plugins are not included in ASTAROT's resource measurements.

## Register a plugin

Check the download warnings and verification details together. Review the plugin details above the permissions before granting access.

Plugin registration, updates and removal are handled under Settings → "Plugins".

1. Open Settings → "Plugins".
2. Press **Choose package (.astarot-plugin)** to select an offline `.astarot-plugin` package, or **Choose folder** to select a folder containing `plugin.json`. You can also drag and drop a single `.astarot-plugin` file or plugin folder onto the page.
3. ASTAROT checks the package in memory before asking for permission: `plugin.json`, OS and architecture match, declared nodes, bundled files and SHA-256 hashes. Undeclared files, symlinks or mismatched hashes are rejected, and nothing is copied until you allow it.
4. Review the package SHA-256, executable SHA-256, declared nodes, bundled files and any declared capabilities (such as resident execution, network access, GPU use, microphone access or virtual microphone output). Tick each confirmation item and press **Allow**.

Permission is asked once on registration. Once allowed, moving the node, changing its output destination, editing non-secret plugin settings or using it in another workflow does not ask again.

You can also add a trusted public HTTPS catalog URL under **External catalogs**. Saving a URL does not connect until you press **Refresh catalog**; ASTAROT does not review external catalogs or the plugins listed in them.

## Start a dictionary plugin offline

Run `astarot-cli plugin doctor` to check for Rust tools. Then run `astarot-cli plugin init my-dictionary` to create a project with source code, a local SDK and a test. Review the code and build it yourself before installing. Native plugins run with your account's permissions.

## Try the built-in example

ASTAROT includes a **Prefix example** plugin so you can try wiring a plugin node safely before installing any third-party program.

1. Open a saved workflow (or copy the default workflow) and add a **Plugin** node.
2. Wire typed chat to the plugin node, and wire the plugin output to a new **SRT** node.
3. In the plugin panel, press **Register** on **Prefix example**, review each confirmation item and press **Allow**.
4. Turn on the plugin node, then save and apply the workflow.
5. Keep VRChat sending off, start file recording in an empty folder and type a test line.
6. Quit ASTAROT to finish the recording. Opening the SRT file shows `[ASTAROT]` at the start of the line.

If you press **Stop all** instead of quitting, ASTAROT stops the plugin without waiting for file writes, so a recording of plugin output stays unfinished.

## Use cases

These seven examples match the plugin slots shown on the home page.

### 1. Read aloud with your own voice engine

Connect an external speech synthesizer (`audio.tts`) to speak approved final text in your chosen voice. The plugin returns mono PCM audio (16, 24 or 48 kHz), which ASTAROT validates before playback. Received speech or screen text is never passed to synthesis, and sending text to a network server or routing audio to a virtual microphone requires separate consent.

### 2. Replace words and phrases

Insert a text transform (`text.final`) before or after translation to fix proper nouns, mask sensitive terms or expand shorthand phrases. You can also connect an output-only sink (`text.sink`) to write logs or archives into the node's private working folder.

### 3. Shape your microphone sound

Insert a live microphone effect (`audio.mic`) ahead of speech recognition, RVC or audio output for noise suppression, equalization or level control (48 kHz mono PCM blocks). Because this passes your original voice before conversion, it requires separate live-voice consent and shows an active indicator while running. Muting cuts input immediately without forwarding raw microphone audio.

### 4. Process your voice

Insert a post-speech effect (`audio.post`) after text to speech to add pitch shifting or other effects to synthesized speech without giving the plugin access to your microphone. If processing falls behind, ASTAROT outputs silence and stops the branch instead of bypassing the effect.

### 5. Read part of a window

Use a screen-region plugin (`screen.region`) to read text from a specific area of a window and feed it into captions or translation. You confirm the target window and region on every start, and ASTAROT crops, scales (up to 1280 px on the long edge) and rate-limits frames (up to 2 frames per second) before sending them. Output is marked receiver-side and cannot be sent to VRChat chat or speech output.

### 6. Drop in custom models

Run speech recognition (`audio.recognize`) or voice conversion (`audio.convert`) models outside the built-in catalog as external workers. Audio AI plugins receive only your own microphone audio (never speaker audio), and GPU or network access requires separate disclosure and consent.

### 7. Small resident automations

Use a resident plugin (`resident`) with event nodes (`event.source`, `event.sink`), receiver-side text input (`text.input`) or quick actions (`actions`) to trigger notifications, log exports or routine tasks from speech start/end, avatar changes, mute changes, the Control Panel, the System Tray or the VR overlay menu.

## Safety and permissions

- Allow only programs you trust. Plugins run under your OS account permissions (offline media workers use OS isolation where required, while text plugins and plugins with network or GPU grants can access files and the network), and ASTAROT cannot block a malicious plugin.
- Updating a plugin (**Update (.astarot-plugin)** or **Update from folder**) requires your permission again and turns the plugin off in your other workflows until you select **Use** in the plugin panel and turn the node back on.
- Wiring the same plugin on both a receiving path (others' speech or screen text) and a VRChat sending path risks exposing received text to others in VRChat. ASTAROT warns you when a workflow is wired this way, and assigns each node a separate working folder.
- Exported workflows exclude plugin IDs, executables and permissions, and imported plugin nodes start off. Before returning to an older ASTAROT version without plugin support, turn off the plugin and save the workflow first.

For full details on permission scopes, **Stop all** behavior and what data ASTAROT sends or stores, see [Privacy](../guide/privacy).

To build and pack your own `.astarot-plugin` archive, see the developer [Plugin development guide](https://github.com/kein5/astarot/blob/main/docs/internals/plugin-development.md).
