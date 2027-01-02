# Inputs and outputs

Choose which inputs to send to the VRChat chatbox and VR subtitles. You can save these choices as a workflow.

## Make a workflow in the route graph

ASTAROT opens on the graph. To copy the default workflow, press the **Edit a copy** icon at the upper left of the graph. To copy another one, open its menu in the list with the right mouse button or Shift+F10 and choose **Duplicate**. **New workflow** starts from a template. Turn on the cards you want, and select a card to change its details, such as the language preset on a translation. The **Save workflow** icon at the upper left of the graph leaves the current conversation running.

To remove the default workflow from the list, stop it, right-click its name or press Shift+F10, and choose **Delete workflow**. Confirm the deletion. The row stays deleted after a restart or update. You can still create workflows from templates. Deleting the row leaves the startup route unchanged.

![Two inputs connected to translation and listed on the right](/screenshots/en/io-flow.webp)

### Add and connect nodes

On an empty canvas, add the first node or choose a template. A mark on an input port means you can connect several wires to it.

1. Press **Add node** and choose what to add.

   Choose a category on the left to see descriptions, or type to search all categories. The buttons above the list filter by port type.

   With an empty search box, use Left and Right to switch categories. Use Up and Down to move through the nodes and Enter to choose one.

   The star at the bottom adds or removes the highlighted node from Favorites. Recent shows the last four kinds you chose. Both lists reset when you quit ASTAROT.

2. Press the place for it on the graph. To stop, press **Cancel** below the graph or Esc.
3. Drag from an output port to an input port on the next card. Audio connects to audio inputs, and text to text inputs. The captions card has two inputs, **Text (original)** and **Text (translated)**. Hover over a port to see its name.

A translation input accepts several wires. A plugin input accepts only one. If you replace a wire by mistake, press **Undo**.

Talk AI, VRC chat, Avatar Link and plugins start off. When a card asks for confirmation, follow the progress indicator and review each step before turning it on. The VRC chat details show which safeguards you cannot change.

Without an Avatar Link node, the workflow follows your Experimental settings as before. To control the link per workflow, add **Avatar Link** under **Extension**. It needs no wires. Turn on the link in Experimental settings and confirm at least one node when you turn it on. **Stop all** resets the values sent to your avatar before closing OSC.

### Choose the engine for speech recognition and speech

Speech recognition (ASR) and text to speech (TTS) have a card for each engine. Choose the card of the one you want in **Add node**.

- **ASR (speech.cpp)** turns speech into text on your PC. **ASR (Groq Whisper)**, **ASR (OpenAI Whisper)** and **ASR (Deepgram)** send the audio to that service. **ASR (Custom Whisper server)** sends it to a server you set up. All but speech.cpp are for Windows.
- **TTS (speech.cpp)** and **TTS (VOICEVOX)** run inside the app. **TTS (external VOICEVOX)**, **TTS (COEIROINK)**, **TTS (AivisSpeech)** and **TTS (SHAREVOX)** use an engine you start yourself ([Read Japanese with VOICEVOX or another engine](./tts#read-japanese-with-voicevox-or-another-engine)). All but speech.cpp read Japanese, and speech.cpp reads the other languages.

Set the model and the API key under Settings → "Speech recognition (ASR)" and "Text to speech (TTS)". You can also choose the voice in the details of a text to speech card, which open on the right when you select it. Only that card uses this voice. For the voices of VOICEVOX and similar engines, the credit and the terms of use are under the choice.

The default workflow runs with the engines chosen in the settings. For older files, follow the [conversion steps](../guide/install#before-update) before editing.

Saving gives its cards the engines they have at that moment, and later changes in the settings do not affect them. To use another engine, replace the card with the one of that engine.

### Turn on a workflow

When asked to switch, check both the running workflow and the one you are about to start.

Press the switch to the right of the workflow's name in the sidebar. **Apply this route** at the upper left of the graph does the same. If another workflow is running, ASTAROT stops it before it switches.

Turning on a workflow also starts the microphone and listening if they are connected to speech recognition. Start translation, speech, the voice changer and chat reading with their icons on the control panel. If something is missing, the workflow stays on and ASTAROT says what is missing.

The row of a running workflow shows the inputs and outputs in use as icons.

### When a card is on but not working

A card that is not working shows a reason. Press it to open the place where you can fix it.

| Reason | What to do and where it opens |
|---|---|
| Off in the panel | Turn on that feature on the control panel |
| No engine selected, No model selected, No voice selected, No API key, Setup needed | Choose or add what is missing on the settings page |
| Runs on Windows only | Replace the card with **ASR (speech.cpp)** |
| Input is off | Turn on the feature connected before it on the control panel |
| Display is off | Turn on **Show captions on the desktop** |
| Sending is off | Turn on **Send message to VRChat** |
| Not saving | Start saving in **Saving to files** |

### Leave before you save

You make, change and save workflows in the graph only. If you open another workflow or the settings, or quit, before you save, ASTAROT asks first. **Keep editing** takes you back with your edits as they were. Edits you discard cannot be brought back.

### Trigger an action with a hotkey or audio level

Apply the workflow to register its hotkeys. For example, connect a Hotkey trigger to a phrase and set the hotkey to `Ctrl+F9`. Choose a different key if a saved action already uses it. ASTAROT pauses hotkeys while you record a new one.

Connect a microphone or speaker to an Audio level trigger and set the threshold in dBFS. The trigger listens only during speech recognition. While the level stays at or above the threshold, it can fire again after each cooldown. It cannot start a screen capture.

### Control which messages get through

Under **Triggers & Control**, use **Rate limit** to pass at most one message per interval. Use **Debounce** to suppress duplicates or messages that arrive too close together. A counter can pass every third message, for example. You can also delay messages or open and close a gate.

- Connect a trigger to **Phrase source** for a fixed reply. Use **Random choice** to pick from a list.
- Connect **Language detect** to **Conditional switch** to route text by language. Detection runs offline. You can also branch by keyword or speaker.
- Under **Recognition & Transform**, use **Replace & filter** with a regular expression to replace matching text. A template can add the speaker's name, and **Text split** can divide long lines for the chatbox.
- To use text you confirm in TRIMASEL, connect **TRIMASEL input** to translation or speech, turn it on and apply the workflow.

### Send text from a foreground field

Connect **Keyboard input** to speech or translation. Turn the node on and apply the workflow. Select the node and choose **Open input**.

Type or paste text and use Enter for line breaks. Check the destinations and select **Send**. Windows with SteamVR and Linux are unverified.

### Match captions to audio

Use **Audio mixer** to combine sources and **Audio gain** to adjust the level. To show captions before you hear the voice, leave **Caption delay** at zero and put **Audio delay** on the audio path. If a preset adds that node, connect it yourself.

### Capture a region or send output locally

Choose an area in **Screen region capture** and review the capture permission. Each button press or hotkey captures one image. Connect the image output to an image input.

The image and its recognized text stay on the receiving side. They cannot reach the VRChat chatbox or public audio. After **Stop all**, you need to confirm capture again.

**Local file append** writes lines to a .txt, .csv or .jsonl file in a folder ASTAROT manages. **Local OSC send** can send only to your PC or a private LAN address.

## Use a workflow from the control panel

The control panel follows the workflow that is on. Its name is at the top, with its switch. Under it is a row of icons: the inputs that its cards use, then translation, then the outputs. The default workflow has all of them.

![The control panel open over the route graph](/screenshots/en/flow-on-screen.webp)

An icon in color on a tinted square is on, and a green dot shows that it runs. Press an icon to turn that part on or off. Hover over it to see its name and state.

- To change to another workflow, open **Other workflows** and turn on its switch. ASTAROT stops what is running before it switches.
- To change its cards, press the **Open in graph** icon beside its name. If the graph holds unsaved edits, ASTAROT asks about them first.
- A faint icon has something missing. Press it to see what, with a link to the page where you add it.
- Turn on sending to VRChat for the first time under Settings → "VRChat". After that, you can turn it on and off here.
- A feature that is on although no card of the workflow uses it has an icon too. You can turn it off there.

**Stop all** at the top right of the panel and **Quit ASTAROT** at the bottom right ask before they stop anything. To change the languages of the default workflow, see [Translation](./translation).

## See and change the workflow from the system tray

The ASTAROT icon in the system tray has a small mark at its lower right for the workflow that is on. Hover over the icon to see its name and the inputs and outputs that run.

| Mark | Meaning |
|---|---|
| None | No workflow is on |
| Green ring with a gap | Starting |
| Green dot | Running |
| Orange ring | On, but nothing runs |
| Orange "!" | Action needed. Hover over the icon to see details |
| Red "×" | Something could not start or stopped with an error. The control panel says why |

The menu of the icon (right mouse button) has the name of the workflow that is on. Choose the name or **Stop all** to stop everything. ASTAROT asks first. While a microphone card of that workflow is on, the menu also has **Mic input**, which turns only the microphone on or off. To change to another workflow, use the sidebar or the control panel.

## Save text, subtitles or speech

Check the file formats under each source before saving. If you see several notices, address the save error first, then review the file warnings.

In the graph, select an input card in your copy and turn on the formats under **File outputs**. TXT saves the original text. SRT saves the original subtitles or the first translation. WAV saves speech before voice conversion. WAV for typed messages excludes Talk AI proxy replies. Turn on text to speech for WAV.

If speech stops unexpectedly, you can play the WAV file to hear the audio saved up to that point. If no speech audio arrives, ASTAROT does not create a WAV file.

Save the workflow and turn it on. Press the file icon on the control panel, and **Saving to files** opens in the main window. Enter the full path to an existing folder or choose one with the folder icon, and press **Check destination folder**. Check the resolved path. If it points to the folder you want, press **Start saving the selected outputs**. Muting the app leaves saving on. TXT and SRT still save any text that arrives. Muting cancels speech synthesis, so no new speech goes to WAV until you unmute. Press **Stop all** to end saving, and confirm it. This also stops the microphone, translation and speech, so turn on what you need again afterwards.

Choose a drive that supports hard links. Otherwise, files keep their .part suffix and the app reports them as incomplete. After you press **Stop all**, wait for the save to finish before closing the app or disconnecting the drive. The app still needs to write the last data and finish the files.

**Saving to files** shows the sequence numbers of saves still in progress and recent completed saves. Check the number before disconnecting the drive. Note any missing data times and file locations there before choosing **Dismiss reviewed warnings for completed saves**. Starting another save keeps these warnings. Closing the app clears them.

Keep the folder in place until saving finishes. If the folder moves while the app finishes a file, check **Saving to files** for the last known path or file name. If only the name appears, search for it in your file manager. The app does not track files moved after the check.

Before adding file outputs to a workflow you use with an older version, duplicate it and edit the copy. If you already changed the original, clear all file outputs and save the workflow again in this version. This restores the format older versions can read.

If the folder fills up, check the file name and the time of the gap. To find unfinished files after a restart, apply the workflow again, enter the folder and press **Find unfinished files in this folder**. On Linux, the app keeps temporary files in a private subfolder named `.astarot-parts-<UID>`, where `<UID>` is your user ID. It also looks for older files directly in the selected folder if it can list that folder. If the app cannot check the private subfolder, it warns you and still lists any older files it finds. Keep a copy of the `.part` file before trying to recover it.

If the private subfolder was renamed, the search misses its files. Enter the renamed folder as the destination and run the search again to find its `.part` files.

The search lists up to 64 files in total. On Linux, it checks the private subfolder first. If it finds 64 files there, it skips the selected folder without a warning. To check both locations yourself, show hidden files in your file manager. Look for names starting with `astarot-` and ending in `.part` in both `.astarot-parts-<UID>` and the selected folder itself. On Windows, check the selected folder directly.

## Share a workflow

Before exporting, compare the list of data the file includes with the list of data that stays on your PC.

Open the menu of the workflow in the sidebar with the right mouse button or Shift+F10, and choose **Export to a file**. The menu beside the name of the open workflow has it too. Review what the file will hold, enter the full path to a new .json file and press **Check destination folder**. Check the resolved path before you press **Export**. The file holds the cards with their places, connections, names and settings, and the languages and translators of the language presets. The dialog shows the names that you gave to cards before you export. The file leaves out the workflow name, devices, reference recordings, chosen plugins, what you agreed to, folder, keys and conversations. Unsaved changes are not in it either. If export fails, a partial file may remain. Choose a new file name and export again before sharing.

To receive a workflow, open the menu of the heading "Workflows" in the sidebar with the right mouse button and choose **Import from a file**. Enter the path to the shared file and press **Import**. The workflow opens in the graph as a new one, with its cards in the same places. If you have unsaved changes, it is only added to the list. Importing starts nothing. Sending to VRChat and Talk AI stay off until you agree to them. Check the devices and models on your PC before you turn it on. You can also import a file from an earlier version, but its cards take the standard places.

## Connect more than one input

A translation node can take text from several sources. Connect typed chat and the output of speech recognition to its input. Both wires stay connected. A plugin takes only one input. Connecting another source replaces the first wire.
