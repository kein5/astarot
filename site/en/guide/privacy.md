# Privacy

Check what a plugin can access before registering it. This page also lists what ASTAROT sends to external services and what it stores on your PC.

## Plugin permissions and safety

Only allow programs you trust. A plugin receives finalized text and runs under your OS account permissions, so it can access files and the network. ASTAROT cannot block a malicious plugin.

### Registration and updates

ASTAROT asks for your permission once before registering a plugin. Registration only copies the executable without running it. Once allowed, you can move the plugin node, change its output destination or use it in another workflow without being asked again.

Updating the plugin program requires your permission again. After an update, the plugin turns off in your other workflows. To use the new version there, select **Use** in the plugin panel and turn on the node.

Using the same plugin on both a receiving path (others' speech or screen text) and a sending path to VRChat risks exposing received text to other people in VRChat. ASTAROT warns you if a workflow is wired this way, and assigns each node a separate working folder so text does not mix unintentionally.

### Trying the example and using your own plugin

To try the built-in example:

1. Add a Plugin node to a saved workflow, and wire typed chat to the plugin and the plugin output to a new SRT node.
2. In the plugin panel, select **Register** on the prefix example, review each confirmation item and select **Allow**.
3. Turn on the plugin node, then save and apply the workflow.
4. Turn off VRChat sending, start file recording in an empty folder and type a test line.
5. Quit ASTAROT to finish the recording. Opening the SRT file shows `[ASTAROT]` at the start of the line.

If you press **Stop all** instead of quitting, the recording of plugin output stays unfinished.

To register your own program, open Settings → Plugins and choose a local `.astarot-plugin` package file or a folder containing `plugin.json` (you can also drag and drop it onto the page). ASTAROT checks the file hashes and declared nodes before asking for permission, and copies nothing until you allow it.

### Stop all and rolling back

**Stop all** stops the running plugin and its helper programs in the same Windows job or Linux process group. On Linux, programs that need to start a separate session or process group may fail to run. Stopping a plugin cannot undo file changes or sent network requests, and cannot stop work already handed off to another service.

**Stop all** ends the plugin without waiting for file writes. If you press **Stop all** or switch workflows before ASTAROT commits a recording of plugin output, the recording stays unfinished. If ASTAROT commits it first, the finished file may appear shortly after you press **Stop all**.

Before returning to an older version without plugin support, turn off the plugin and save the workflow. Otherwise the older version opens the whole workflow as read-only.

## Usage data

If you agree to send usage data, ASTAROT sends its developers two kinds of events to fix bugs and learn which features run well on which PCs. You can turn this off under Settings → "Advanced" → "Send usage data".

| Event | When | What it holds |
|---|---|---|
| The app started | Once a day | The time sent, app version, OS and its version, display language and PC hardware |
| An error happened | Once a day for each kind of error | The same fields, plus the fixed name for the kind of error (its error code) |

PC hardware includes:

- the CPU name and number of logical cores
- memory size, rounded to a common step such as 8, 16 or 32 GB
- for up to four GPUs: name, integrated or discrete type, video memory size and driver version (when readable)

![The dialog that asks about usage data](/screenshots/en/telemetry-notice.webp)

Open "See what gets sent" to review the fields and values before deciding.

To check delivery history, go to Settings → "Advanced" and open "See what gets sent". Under "What has been sent", entries appear newest first and show "Sent" or "Did not arrive".

- Conversation text and audio, microphone and speaker names, user names, the PC name and file paths are never sent.
- The receiver does not store your IP address or any identifier for your PC. Because it runs on Cloudflare, however, Cloudflare receives your IP address to handle the connection.
- The receiver records when each event arrived and the country derived by Cloudflare from the connection address.
- No PC identifier is sent, though an unusual hardware combination can suggest that two events came from the same PC.
- Before sending anything, ASTAROT shows a dialog explaining what gets sent and sends nothing until you choose "Send" or "Don't send". Choosing "Decide later" closes the dialog and shows it again on the next start.
- Starting ASTAROT with the environment variable `ASTAROT_TELEMETRY` set to `off` disables sending regardless of the setting. The earlier name `VRCT_TELEMETRY` also works.

Upstream VRCT's usage reporting (Aptabase telemetry) is not used. Even if an old key file remains, nothing is sent to upstream.

## What is sent outside

Turning off usage data does not make every feature offline. Services you choose still receive the data needed to run.

### Services and data sent

#### Translation, speech recognition and conversation services

| Feature | Sent to | What is sent |
|---|---|---|
| Machine translation APIs (DeepL, Google Cloud, Papago) | The service you choose | The text to translate |
| LLM translation engines (OpenAI, Gemini, Groq, OpenRouter, PLaMo, OpenAI-compatible, LM Studio, Ollama) | The service or server you choose | The text to translate and up to five recent messages (your chat and microphone utterances and others' speech from speaker transcription), each with a timestamp (hour and minute). When speaker diarization is on, voice labels ("A", "B" and so on) are included without the names you assigned |
| Checking translation and speech recognition engines | Services whose API key you saved | The API key and a model-list request. At startup this goes only to the selected engines, and to other engines when you select them. No conversation is sent |
| Cloud speech recognition (Groq Whisper, OpenAI Whisper, Deepgram, custom Whisper server) | The service or server you choose | The audio of each utterance |
| [Talk AI](../features/talk-ai) (OpenAI Realtime, Gemini Live or your vLLM-Omni server) | The service or server you choose (asks for consent on every start) | Microphone audio until the session ends, your instructions, and (only after you start screen sharing and agree separately) images of the shared window, headset view or monitor |
| [Talk AI proxy conversation](../features/talk-ai-proxy) (experimental) | OpenAI or the OpenAI-compatible server you choose (asks for consent on every start) | Your call names, situation note and recent speech as text (the newest line from Listening and up to 12 earlier lines, including prior proxy replies). Each line includes elapsed seconds and, when speaker diarization is on, voice labels ("A", "B" and so on) without assigned names. No audio or microphone input is sent |

#### Downloads, VRChat integration and update checks

| Feature | Sent to | What is sent |
|---|---|---|
| Model downloads | Hugging Face | The download request |
| In-app VOICEVOX runtime and voice pack downloads | GitHub (`github.com`, `release-assets.githubusercontent.com`) | The download request, after you agree to the terms |
| Voice changer (RVC) runtime download | Hugging Face, NuGet (`api.nuget.org`, for ONNX Runtime) and PyPI (`files.pythonhosted.org`, for NVIDIA GPU libraries) | The download request |
| GPU translation runtime download (ONNX Runtime CUDA or DirectML build) | NuGet (`api.nuget.org`), and PyPI (`files.pythonhosted.org`) for NVIDIA libraries in the CUDA build | The download request |
| llama.cpp server download for translation LLMs | GitHub (`github.com`, `release-assets.githubusercontent.com`) | The download request |
| Sending to the chatbox | VRChat (OSC; your PC by default, or the device set in "OSC IP address") | The text you send |
| VRChat integration (OSCQuery, can be turned off) | Your PC only (mDNS; nothing leaves your PC) | A running-app notice named `ASTAROT:<start time>` with its ports. It contains no PC name or user name |
| Usage data (can be turned off) | The developers of ASTAROT (Cloudflare) | App start, error kind and PC hardware |
| Update check (at start, can be turned off) and update download | Both Stable and Beta channels query GitHub through the developers of ASTAROT (Cloudflare); downloads come from GitHub | A latest-version check and download request. No conversation, voice or settings. Not run on deb or rpm installs |

### Local processing and API key handling

The translation engine you choose also translates speech heard from others via speaker transcription and chat bubbles read by chat reading.

If you download "ONNX Runtime · DirectML", its license states that DirectML may collect information about you and your usage and send it to Microsoft.

The following components run locally on your PC:

- local translation models
- the bundled `speech.cpp` servers (speech output, local speech recognition and realtime captions)
- in-app VOICEVOX (after its runtime and voice packs are downloaded)
- the voice changer (RVC)
- chat reading (OCR)

Images used for chat reading and the `.vrm` file chosen for the Talk AI avatar also stay on your PC.

You choose the speech recognition engine yourself the first time you turn transcription on. Audio is never sent to an engine you did not choose, and ASTAROT does not switch engines on its own when a Local (`speech.cpp`) model is missing.

When you change the URL of an OpenAI-compatible server or Custom Whisper server, you must enter the API key again. A saved key is never sent automatically to a new URL.

### Servers on another PC on your LAN

- If you configure an external `speech.cpp` server, VOICEVOX-family engine, COEIROINK or translation server on another PC on your LAN, the audio or text for enabled features is sent to that PC.
- Plain `http://` and `ws://` connections to another PC on your LAN are not encrypted, and Settings shows a warning while such a URL is configured. Plain HTTP and WebSocket are refused on `100.64.0.0/10` (such as Tailscale), where `https://` or `wss://` is required.
- Optional API keys for external `speech.cpp` servers are stored in the OS credential store instead of `config.json`. Changing the URL while a key is saved asks you to re-enter or remove the key so it is never sent automatically to the new URL.

## What is stored on your PC

- **Settings file (`config.json`)**: stores the keys for the OBS browser source and WebSocket.
- **API keys**: keys for translation, speech recognition and [Talk AI](../features/talk-ai) (OpenAI Realtime and Gemini Live, stored separately from other keys) are kept in the OS credential store rather than `config.json` (Credential Manager on Windows, Secret Service such as GNOME Keyring or KWallet on Linux). Up to 0.5.2, keys were stored in `secrets.json` beside `config.json` (encrypted for the signed-in user on Windows); starting an updated version moves them to the credential store. Any key that cannot be moved stays in `secrets.json` and keeps working. On Linux, if no keyring is running or it is locked, a newly entered key lasts only until ASTAROT closes.
- **Logs**: records of app activity. Remove personal data and conversation text before sharing them in a bug report.
- **Conversation logs**: saved as text files only when "Auto save message logs" under Settings → "Advanced" is turned on.
- **Saved phrase audio**: copies of the WAV files you chose and voices you recorded, stored in the `saved_phrases` folder beside `config.json`. Selecting "Remove" under Settings → "Saved phrases" detaches the audio and attempts to delete the file. If deletion fails, ASTAROT retries the next time any phrase audio changes, though the file may still remain.

For file locations, see [Install](./install) and [Troubleshooting](./troubleshooting).

## Servers that run on your PC

The OBS browser source and WebSocket run only when you turn them on. By default they accept connections only from your PC (`127.0.0.1`), and connecting requires the key in the URL (see [OBS and WebSocket](../features/integrations)).
