# Inputs and outputs

> **Beta** This page starts with workflows, which are new in the 0.10.0 beta. For 0.9.0 and 0.8.0, see [Earlier versions](#earlier-versions).
>
> The screens described here come in a version after 0.10.0-beta.2. In 0.10.0-beta.2, the control panel calls workflows "plans", and you can also change them there with **Duplicate plan** and **Save plan**. Save before you quit, because quitting drops unsaved edits in the graph without asking.

Choose which inputs to send to the VRChat chatbox and VR subtitles. You can save these choices as a workflow.

## Make a workflow in the route graph (beta)

ASTAROT opens on the graph. To copy the default workflow, press the **Edit a copy** icon at the upper left of the graph. To copy another one, open its menu in the list with the right mouse button or Shift+F10 and choose **Duplicate**. **New workflow** starts from a template. Turn on the cards you want, and select a card to change its details, such as the language preset on a translation. The **Save workflow** icon at the upper left of the graph leaves the current conversation running.

### Add and connect nodes

1. Press **Add node** and choose what to add.
2. Press the place for it on the graph. To stop, press **Cancel** below the graph or Esc.
3. Drag from the dot of an output to the dot of an input on the next card. Audio connects to audio inputs, and text to text inputs. The captions card has two inputs, **Text (original)** and **Text (translated)**. Hover over a dot to see its name.

A translation input accepts several wires. A plugin input accepts only one. If you replace a wire by mistake, press **Undo**.

A new card starts on, except Talk AI, VRC chat and plugins, which start off. The first time you turn on Talk AI or VRC chat, ASTAROT asks you to confirm what will happen.

### Choose the engine for speech recognition and speech

Speech recognition (ASR) and text to speech (TTS) have a card for each engine. Choose the card of the one you want in **Add node**.

- **ASR (speech.cpp)** turns speech into text on your PC. **ASR (Groq Whisper)**, **ASR (OpenAI Whisper)** and **ASR (Deepgram)** send the audio to that service. **ASR (Custom Whisper server)** sends it to a server you set up. All but speech.cpp are for Windows.
- **TTS (speech.cpp)** and **TTS (VOICEVOX)** run inside the app. **TTS (external VOICEVOX)** and the cards of COEIROINK, AivisSpeech and SHAREVOX use an engine you start yourself. All but speech.cpp read Japanese, and speech.cpp reads the other languages.

Set the model and the API key under Settings → "Speech recognition (ASR)" and "Text to speech (TTS)". You can also choose the voice in the details of a text to speech card, which open on the right when you select it. Only that card uses this voice. For the voices of VOICEVOX and similar engines, the credit and the terms of use are under the choice.

The default workflow runs with the engines chosen in the settings. So does a workflow made with an earlier version, until you save it. Saving gives its cards the engines they have at that moment, and later changes in the settings do not affect them. To use another engine, replace the card with the one of that engine.

### Turn on a workflow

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

## Use a workflow from the control panel

The control panel follows the workflow that is on. Its name is at the top, with its switch. Under it is a row of icons: the inputs that its cards use, then translation, then the outputs. The default workflow has all of them.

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
| Orange "!" | Something needs you. Hover over the icon to see what |
| Red "×" | Something could not start or stopped with an error. The control panel says why |

The menu of the icon (right mouse button) has the name of the workflow that is on. Choose the name or **Stop all** to stop everything. ASTAROT asks first. While a microphone card of that workflow is on, the menu also has **Mic input**, which turns only the microphone on or off. To change to another workflow, use the sidebar or the control panel.

## Save text, subtitles or speech (beta)

In the graph, select an input card in your copy and turn on the formats under **File outputs**. TXT saves the original text. SRT saves the original subtitles or the first translation. WAV saves speech before voice conversion. WAV for typed messages excludes Talk AI proxy replies. Turn on text to speech for WAV.

If speech stops unexpectedly, you can play the WAV file to hear the audio saved up to that point. If no speech audio arrives, ASTAROT does not create a WAV file.

Save the workflow and turn it on. Press the file icon on the control panel, and **Saving to files** opens in the main window. Enter the full path to an existing folder or choose one with the folder icon, and press **Check destination folder**. Check the resolved path. If it points to the folder you want, press **Start saving the selected outputs**. Muting the app leaves saving on. TXT and SRT still save any text that arrives. Muting cancels speech synthesis, so no new speech goes to WAV until you unmute. Press **Stop all** to end saving, and confirm it. This also stops the microphone, translation and speech, so turn on what you need again afterwards.

Choose a drive that supports hard links. Otherwise, files keep their .part suffix and the app reports them as incomplete. After you press **Stop all**, wait for the save to finish before closing the app or disconnecting the drive. The app still needs to write the last data and finish the files.

**Saving to files** shows the numbers of saves still in progress and recent saves that finished. Check the number before disconnecting the drive. Note any missing data times and file locations there before choosing **Dismiss reviewed warnings for completed saves**. Starting another save keeps these warnings. Closing the app clears them.

Keep the folder in place until saving finishes. If the folder moves while the app finishes a file, check **Saving to files** for the last known path or file name. If only the name appears, search for it in your file manager. The app does not track files moved after the check.

Before adding file outputs to a workflow you use with an older version, duplicate it and edit the copy. If you already changed the original, clear all file outputs and save the workflow again in this version. This restores the format older versions can read.

If the folder fills up, check the file name and the time of the gap. To find unfinished files after a restart, apply the workflow again, enter the folder and press **Find unfinished files in this folder**. On Linux, the app keeps temporary files in a private subfolder named `.astarot-parts-<UID>`, where `<UID>` is your user number. It also looks for older files directly in the selected folder if it can list that folder. If the app cannot check the private subfolder, it warns you and still lists any older files it finds. Keep a copy of the .part file before trying to recover it.

If someone renames the private subfolder, the search misses its files. Even if the search finds nothing, ask whoever renamed the folder for its new location. Enter that folder as the destination and run the search again to find its `.part` files.

The search lists up to 64 files in total. On Linux, it checks the private subfolder first. If it finds 64 files there, it skips the selected folder without a warning. To check both locations yourself, show hidden files in your file manager. Look for names starting with `astarot-` and ending in `.part` in both `.astarot-parts-<UID>` and the selected folder itself. On Windows, check the selected folder directly.

## Share a workflow (beta)

Open the menu of the workflow in the sidebar with the right mouse button or Shift+F10, and choose **Export to a file**. The menu beside the name of the open workflow has it too. Review what the file will hold, enter the full path to a new .json file and press **Check destination folder**. Check the resolved path before you press **Export**. The file holds the cards with their places, connections, names and settings, and the languages and translators of the language presets. The dialog shows the names that you gave to cards before you export. The file leaves out the workflow name, devices, reference recordings, chosen plugins, what you agreed to, folder, keys and conversations. Unsaved changes are not in it either. If export fails, a partial file may remain. Choose a new file name and export again before sharing.

To receive a workflow, open the menu of the heading "Workflows" in the sidebar with the right mouse button and choose **Import from a file**. Enter the path to the shared file and press **Import**. The workflow opens in the graph as a new one, with its cards in the same places. If you have unsaved changes, it is only added to the list. Importing starts nothing. Sending to VRChat and Talk AI stay off until you agree to them. Check the devices and models on this computer before you turn it on. You can also import a file from an earlier version, but its cards take the standard places.

## Earlier versions (0.9.0 and 0.8.0) {#earlier-versions}

> **0.9.0** Open Inputs and outputs on the control panel in the system tray. The animated diagram, desktop route overlay and VR routes window are unavailable.

The steps and screenshots below are for 0.8.0 unless marked otherwise.

See, as a graph, where your voice and your chat go with the current settings. For your latest speech and chat, it also shows how long each step took. Every time is in ms (milliseconds).

It only shows things. It changes no setting and no audio route.

## What you need (0.8.0)

Open ASTAROT. To see a measured route, send a chat message or use microphone input.

## Steps (0.8.0)

### See it on the main screen

Press "Inputs and outputs" in the bar at the top of the main screen. A panel opens above the conversation log. Press the button again, or "Close", to close it.

![The "Inputs and outputs" panel: lines run from your voice and chat on the left, through translation and speech, to the outputs on the right](/screenshots/en/io-flow.webp)

Inputs are on the left, the steps in the middle and the outputs on the right, joined by lines. Lines from your voice are blue, lines from chat purple.

- Each step shows its setting and time (for example, Translation Japanese → English, 212 ms).
- Text to speech and the voice changer are shared by voice and chat. A line also runs from your microphone straight into the voice changer.
- Each output shows the latest time from each input, and what it does: what the chatbox gets (the original, the translation or both), and whether the voice VRChat hears is converted.
- Outputs not in use are dashed boxes with no line into them. The reasons are listed under the graph (for example, off in the settings, TTS is off).
- The lines your latest message took are lit. When a new message arrives, a light runs along them once.
- When VRChat uses your microphone directly, without going through ASTAROT, a dotted line runs from the microphone.

Under the graph, a timeline for each of your voice and chat shows the latest message's steps as bars, with recent totals and their median.

While the microphone is off, the graph still shows where your voice would go once it is on. In a narrow window the graph scrolls sideways.

The panel also shows the GPU memory (VRAM) in use: what ASTAROT uses, split into speech recognition and speech, the voice changer, and the rest (translation, chat reading, the screens), beside the whole GPU's use. It is read every 2 seconds, only while the panel is open.

#### What the times mean

| Item | Meaning |
|---|---|
| Speech recognition | How long recognizing the cut-out speech took. Shown only without realtime speech recognition. |
| Waiting | From receiving the realtime recognition result to starting on it |
| Translation | How long translation took |
| Handing to outputs | From the end of translation until the message was handed to the chatbox, captions and the rest |
| Chatbox | When the message was sent to VRChat |
| Speech synthesis | The part of the way to the first sound spent making the voice, on its own row before "Text to speech". |
| Text to speech | When the first sound of speech was played. Through the voice changer, when it began going to the voice changer. |
| Voice changer (guide) | The voice changer's round trip: the recent median, not this message's own time |

#### Where the count starts

Times count from a point that depends on the input. The panel says which.

- A chat counts from when the app accepted it.
- Realtime speech recognition counts from its final result. The app does not know when you stopped speaking, so the time from then to the final result is not included.
- Other speech recognition counts from the start of recognition.

### Show it on the desktop

Under Settings → "Captions and VR" → "Desktop caption overlay", turn on "Show inputs and outputs on the desktop". Where your latest inputs went, and how long each step took, appear to the left of the captions: the input, translation and the outputs, joined by arrows. It works with the captions turned off too.

![Inputs and outputs at the lower left of the screen, with captions on the right](/screenshots/en/flow-on-screen.webp)

The background is a drawing for this page.

- "Inputs shown on the desktop" picks 1 to 3 inputs. It starts at 1.
- While the voice changer runs, its round trip is shown as well.
- Like the captions, you can click through it to the window underneath, and it never takes keyboard input away from that window. It works where the desktop caption overlay works.

### In VR (0.8.0)

> **0.8.0** This window is in the VR UI of 0.8.0 and earlier, and 0.9.0 does not have it. The VR UI itself is part of 0.9.0 and earlier.

With the VR UI on, press "Inputs and outputs" on the wrist launcher to open its window. It shows the same graph as the main screen and the times of your newest input. VR cannot scroll, so the boxes show only names and times.

![The "Inputs and outputs" window in VR](/screenshots/en/vr-io-flow.webp)

### What is kept

The times are used only inside the app. They are not written to a file or sent anywhere. Only the recent ones are kept, and they are gone when the app closes.

::: details What has been checked
- On Windows 11, with a development build, sending a chat showed its times in the panel and on the desktop. Translation and sending to VRChat were off.
- That the time of speech is added to its message was checked by an automated test with a test speech server.
- Microphone speech, the voice changer and the view in VR have not been checked on real hardware yet. The VR window was checked on a test page of the same size.
:::

## Check that it works (0.8.0)

Send a message, then check the highlighted route and the latest timings under the graph.

## Troubleshooting (0.8.0)

If an output has no line into it, check the reason shown under the graph.
