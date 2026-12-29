---
route: transcription
---

# Speech recognition (ASR) and realtime captions

ASTAROT turns your voice and other players' voices into text. The settings are under Settings → "Speech recognition (ASR)".

What you and others say appears as text in "Log" in the sidebar, and in the VR caption overlay too. "Multiple lines" shows what you and others say while it is still being recognized; "Single line" shows only the game audio, once a sentence is final (and translated, when translation is on).

Under Settings → "Speech recognition (ASR)" → "On your PC (speech.cpp)", download Silero VAD in "Voice activity detection (VAD)" and a recognition model in "Speech recognition". Check the license and size, then agree to download. If no engine is selected, "Local (speech.cpp)" is selected automatically when the download finishes. If you already use a cloud engine, it stays selected.

![Download options for Silero VAD and speech recognition models](/screenshots/en/asr-models.webp)

You can choose a recognition model for each input. Press "Use for Mic input" or "Use for Listening" on a model's card, or choose it in "Mic input's model" and "Listening's model".

At first, recognition listens for the languages of the language preset. To change that, choose a language in "Mic input language" and "Listening language". If you [choose a fallback model](../guide/models), you can also choose the languages it recognizes.

When you turn on a workflow with the microphone or listening connected, recognition starts too. To start or stop one of them, press the "Mic input" or "Listening" icon on the control panel.

## Microphone captions in a separate process

If you run your own speech.cpp server with a recognition model and Silero VAD, select "External server" in Speech recognition settings. Enter its local URL, such as `http://127.0.0.1:8080`, and the model ID. These settings also apply to Listening.

Choose "Allow for captions only" to pass microphone audio through a separate ASTAROT process. Turn on Mic input to start. The captions stay out of chat, speech playback and Talk AI. If the process stops, check the server and turn Mic input on again.

Review access again after an app update or a change of server or model. Choose "Revoke and use direct recognition" to restore the usual message outputs the next time you start Mic input.

## What you need

The speech recognition (ASR) server that comes with the app (speech.cpp) needs two models:

- a recognition model, which turns speech into text
- Silero VAD, which finds where someone is speaking

Neither comes with the app: download them, or point to files you have ([Model downloads](../guide/models), [Use your own models](../guide/custom-models#asr)).

| Model | Languages | Size | License |
|---|---|---|---|
| Qwen3-ASR 0.6B / 1.7B | 30 languages, detects the language | 0.78 / 2.03 GiB | Apache-2.0 |
| Parakeet TDT-CTC 0.6B ja dialogue | Japanese only (tuned for conversation) | 0.62 GiB | CC BY 4.0 |
| Parakeet TDT-CTC 0.6B ja | Japanese only | 0.62 GiB | CC BY 4.0 |
| ReazonSpeech v2 | Japanese only | 0.62 GiB | Apache-2.0 |
| Kanaria v1.0 | Japanese only | 0.26 GiB | Apache-2.0 + MIT |
| Parakeet TDT 0.6B v3 | 25 European languages, detects the language (no Japanese) | 1.17 GiB | CC BY 4.0 |
| Haas-ja v1.0 | Japanese only | 0.61 GiB | Apache-2.0 |
| Haas-ja v1.5 | Japanese only | 0.64 GiB | Apache-2.0 |
| Cohere Transcribe 2.0 / 2.0 Nano | 14 languages, detects the language | 2.14 / 0.46 GiB | Apache-2.0 |
| Nemotron 3.5 Transcribe 30B-A4B | 40 languages (a large model) | 17.69 GiB | OpenMDW-1.1 |
| Silero VAD v6.2 · F32 | (finds where speech starts and ends) | about 1.2 MB | MIT |

The sizes are those of the file speech.cpp fetches by default. Each recognition model also comes in other file types (quantizations), which you choose when you download it ([Downloading models](../guide/models)).

With the bundled server, microphone captions and game audio captions can use different models. Choose them under "Mic input's model" and "Listening's model" in "On your PC (speech.cpp)", from the recognition models on your PC; the catalog below downloads them and says which input uses each. Listening starts as "Same as Mic input", one model for both. Another model runs on a second server, so the two use more memory. With the screen in Japanese, First-run setup picks a model that detects the language (Qwen3-ASR 1.7B when the GPU has room, otherwise Qwen3-ASR 0.6B) for Listening.

- If you talk with people who do not speak Japanese, choose Qwen3-ASR.
- "Detect automatically (auto)" needs a model that can detect the language, such as Qwen3-ASR.

## Steps

![Microphone selection and switches for translation and captions](/screenshots/en/transcription.webp)

After a restart, captions start off.

The first caption can take a while after you turn a switch on, because the model and the GPU are still getting ready. ASTAROT waits up to 120 seconds for the first result.

After that, captions stop if a result takes more than 15 seconds. ASTAROT does not reconnect by itself, so turn the switch on again ([Error messages and codes](../guide/error-messages#captions)).

"Listening" reads the sound that goes to the chosen speakers. While nothing plays, it is treated as silence.

::: info Other players' words are not sent to VRChat
What ASTAROT transcribes from game audio is never sent to your chatbox or played into your microphone.
:::

### Only my voice (experimental)

Open Settings → "Experimental" and turn on "Only my voice (experimental)". Changing the switch stops Mic input. Stop Listening too before you enroll. Choose local Haas-ja v1.5 and set up [speaker diarization](#tell-speakers-apart) on a GPU. Read the notice and select "I agree. Record my voice". When recording starts, speak alone into the selected microphone. Recording stops after 10 seconds. You can cancel registration or leave the page to discard the recording. Start Mic input when you are ready.

ASTAROT keeps 192 numbers on your PC. They can identify your voice in another recording. ASTAROT keeps no copy of the recording. Shared settings exclude the numbers, but a folder backup can include them. You can delete the data on the same page.

With "Allow for captions only", you see microphone captions only on the desktop. To restore VR captions, turn off "Only my voice" and restart Mic input.

With regular Mic input, check quiet lines even if your voice matches. Without a match, check the line in the message box before translation or sending. This also applies after deletion, to speech shorter than two seconds and when ASTAROT detects overlapping voices. Focus helps follow your voice, but a match cannot guarantee that every word is yours. Similar voices can mix and quiet speech can be missed. The large VR log skips microphone previews and lines without a match. In [one test with four speakers](https://github.com/kein5/astarot/issues/2489), a threshold of 0.72 accepted all 48 same-speaker pairs and rejected all 144 different-speaker pairs after 10 seconds of enrollment. Results with other microphones or speakers may differ. Keep "Check recognized lines before sending" on to review every line.

### Tell speakers apart

Listening captions can show who is speaking. ASTAROT tells the voices apart and marks them "Speaker A", "Speaker B" and so on.

To use it, download and apply the diarization model under "On your PC (speech.cpp)" → "Telling speakers apart (optional)". This is the model that tells speakers apart (Nemotron 3 Diarization, about 106 MB, OpenMDW-1.1). It is used from the next time the server starts. To stop using it, clear "Diarization GGUF path (optional)".

- The conversation log shows "Speaker A". In the VR caption overlay, "Multiple lines" shows it after "Receive" and "Single line" above the words.
- The OBS browser source shows the letter above the words, and WebSocket messages carry it too ([OBS and WebSocket](./integrations#who-spoke)).
- Open a line in Log and press the pencil beside a speaker to name them for this Listening session. The log and captions use the name. Clear the field and confirm to return to the letter.
- Speakers are told apart by the sound of their voices, so their names are not known. People with similar voices can be taken for one person.
- When two people speak with little pause, their words end up in one caption. It then shows both, as "Speaker A, B".
- Each time you turn on "Listening", the letters are handed out again, so "Speaker A" may not be the same person as last time.
- Each caption takes about 0.3 seconds longer to be finalized (measured on an RTX 3060 Ti).
- A GPU is needed. A CPU alone cannot keep up, so while the server runs on the CPU, speakers are not told apart even with the model.
- Mic input captions do not tell speakers apart.

### Paste what you say into an input field

With "Voice typing mode" on under Settings → "Captions and VR", what you say is transcribed and pasted into an input field in VRChat or another app. The paste goes through the clipboard.

- While SteamVR is running, it brings the window of the app SteamVR is running (VRChat, for example) to the front and pastes there.
- When SteamVR is not running, the text is only copied to the clipboard.

On Linux it pastes into apps that run as X11/XWayland windows, such as VRChat under Proton. On KDE, the desktop asks once whether ASTAROT may control input devices when it first pastes. It cannot paste into a native Wayland window; the text is copied to the clipboard only.

### Choose the speech recognition engine (Windows) {#engines}

On Windows, the speech recognition used by the control panel's "Mic input" and "Listening" switches is chosen under Settings → "Speech recognition (ASR)" → "Transcription engine used for speech recognition". If you turn transcription on before choosing an engine, a "Choose speech recognition" screen opens.

The engines are grouped into local and API options. The selector lists them under those two headings, and the settings below follow the same order.

- "On your PC (speech.cpp)": with "Local (speech.cpp)", audio is turned into text by a speech.cpp server on your PC, and it never leaves your PC. The switches run realtime captions. It needs a recognition model and Silero VAD ([What you need](#what-you-need)). Download them under "On your PC (speech.cpp)", or register model files of your own ([Use your own models](../guide/custom-models#asr)); a model you registered is marked "Your model".
- "API (cloud or your own server)": Groq Whisper, OpenAI Whisper, Deepgram and Custom Whisper server. Audio is sent to that service or server to be turned into text. An engine can be chosen once you open its line and register its API key. Custom Whisper server is a Whisper server you provide yourself, marked "Your server" ([Use your own models](../guide/custom-models#whisper-server)). At start the app contacts only the engine you have selected and servers running on your PC; any other engine has its key checked when you select it.

From 0.10.0, a saved workflow recognizes with the engine of its card. The choice here is for the default workflow and for older workflows that still use the default engine ([Choose the engine for speech recognition and speech](./io-flow#choose-the-engine-for-speech-recognition-and-speech)).

The app never switches from the engine you chose to another one on its own. Switching between "Local (speech.cpp)" and another engine turns "Mic input" and "Listening" off if they were on. Turn them on again to start with the new engine.

Local (speech.cpp) transcribes the languages its recognition model supports (30 languages with Qwen3-ASR, Japanese only with Haas-ja, Kanaria, ReazonSpeech, Parakeet ja and Parakeet ja dialogue). For other languages, use an API engine.

"Bundled server" and "External server" under "ASR server", first in "On your PC (speech.cpp)", are both speech.cpp servers. The external server is a speech.cpp server you start yourself on your PC or on another PC on your LAN. When the external server runs on your PC, audio stays on your PC; when it runs on another PC on your LAN, audio is sent to that PC ([Privacy](../guide/privacy#servers-on-another-pc-on-your-lan)).

On Linux, "Mic input" and "Listening" always run realtime captions, whatever engine is chosen.

## When a line ends

By default, realtime recognition ends a line after 350 ms of silence. If you set a different interval, ASTAROT uses yours.

## Show sounds in captions

Turn on "Sound captions" in Experimental and start Listening. CED-Tiny identifies sounds such as applause and laughter offline. It may miss or misidentify a sound.

## Term dictionary

Remove control characters from terms and readings. ASTAROT strips C1 controls and treats a single UTF-8 BOM at the start of a file as a header.

In Speech recognition settings, search for "Term dictionary". Enter a term with its readings, such as `猫=ねこ`, and press Add. Search by spelling or reading to edit or remove a term. To import a dictionary, enter its HTTPS URL and preview the terms. Applying the preview replaces your terms and turns off the built-in terms. Cancel to keep your dictionary.

## Check that it works

Speak into the microphone or play game audio, depending on the input you enabled. Check that the recognized words appear in the conversation log.

## Troubleshooting

### If you used Whisper in an earlier version {#whisper}

The Whisper that ran inside the app went away in 0.3.0. Speech is now turned into text on your PC by "Local (speech.cpp)". The cloud Whisper engines (Groq Whisper, OpenAI Whisper, Custom Whisper server) work as before.

- If Whisper was your engine under "Transcription engine used for speech recognition" in 0.2 or earlier, 0.6.0 does not carry that choice over: no engine is selected. Choose one again in [First-run setup](../guide/first-setup) or Settings → "Speech recognition (ASR)". Versions 0.3 to 0.5 switched a Whisper choice to "Local (speech.cpp)" and showed a notice once.
- The Whisper model type and the processing device settings are gone. The recognition thresholds remain under "Whisper result filtering", used by Groq Whisper, OpenAI Whisper (whisper-1) and a custom Whisper server.

Whisper models downloaded by 0.2 or earlier are no longer used. From 0.6.0 the app neither counts nor removes them. To free the space, delete the `whisper` folder in `weights` inside the data folder ("Where settings and data are stored" in [Install](../guide/install)).

::: details What was checked
Telling speakers apart was checked on Windows 11 with conversations of two to six synthetic voices, not with human voices. The results are in the developers' [record](https://github.com/kein5/astarot/blob/main/docs/records/speaker-diarization-2026-11-13.md).
:::

See [Troubleshooting](../guide/troubleshooting) for fixes by symptom.
