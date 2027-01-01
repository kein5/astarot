# Quick Chat and hotkeys

Quick Chat is a small window for sending text while you stay in your game, and hotkeys switch features with a key press. Both are set up under Settings → "Hotkeys". A phrase you use often can be saved and sent with one key, and it can play a sound of its own instead of being read aloud. Saved phrases are an experimental feature: turn on "Saved phrases" under Settings → "Experimental", then set them up under Settings → "Saved phrases".

![Settings → Hotkeys](/screenshots/en/hotkeys.webp)

## What you need

Check Settings → "Hotkeys" for the shortcut assigned to Quick Chat. If another app uses Ctrl+Shift+Q, choose a different shortcut.

## Steps

### Send text from a small window (Quick Chat)

You can keep typing while sending is unavailable.

You can send text from the Quick Chat window without bringing ASTAROT's main window forward. It works even while the main window is minimized. While Quick Chat is open, it stays in front of other windows.

- To check or change the shortcut, find "Open quick chat" in "Quick Chat" under Settings → "Hotkeys". You can also press "Open input window" there.
- Enter sends the text, and Shift+Enter adds a line break. With "Send message button" under Settings → "Appearance" set to "Show and disable sending using the Enter key.", Enter adds a line break.
- Esc closes it. Your draft is kept.
- While a message waits to be confirmed, you cannot send another one. If it is not sent, your draft stays and the window says why.
- "Auto clear message box" works here as it does in the main window.

Quick Chat is a window on your desktop. ASTAROT has no Quick Chat panel in VR, and it does not keep the keys you press from reaching VRChat.

Translation, sending to the chatbox and speech work the same as when you send from the main window.

#### When delivery is unconfirmed

If delivery is still unconfirmed after five seconds, select "Edit draft" to keep typing. Check whether the message arrived before you send it again.

#### Assign hotkeys on Wayland

Choose a key under Settings → Hotkeys and leave the page. If the desktop asks, confirm the shortcut. Reopen Hotkeys to see which key the desktop assigned. If registration fails, select "Retry hotkey registration".

### Send a saved phrase

You can save up to 8 phrases and send each with its own key. They suit phrases you use again and again, such as a greeting or "I have no mic, I talk in text".

Saved phrases are still being tested. Turn on "Saved phrases" under Settings → "Experimental" first; the "Saved phrases" page then appears in the menu. While it is off, the keys do nothing, but your phrases and keys are kept.

- Under Settings → "Saved phrases", write the phrase in the fields "Saved phrase 1" to "Saved phrase 8". It is saved when you leave the field or press Enter. All are empty at first.
- Expand the phrase to preview its audio. Assign a key beside the phrase, such as "Key for saved phrase 1", and that key sends the phrase. No key is assigned at first.
- A phrase you send works the same as text sent from the input box. Your settings control whether ASTAROT translates the phrase, sends it to the chatbox or reads it aloud. It is read aloud only while "Text to speech (TTS)" is on. It is read in the changed voice while "Voice changer (RVC)" is on and "Speak through voice conversion" under Settings → "Text to speech (TTS)" → "More settings" is "On". A phrase with audio plays the audio instead (see the next section).
- A phrase is one line of up to 500 characters. VRChat's chatbox shows up to 144 characters.
- Pressing the key of a slot with neither a phrase nor audio sends nothing, and a notice says which slot is empty.
- In the tray's control panel, the saved phrases with text or audio in them are also listed. Pressing one sends it.

### Add audio to a saved phrase

A saved phrase can have a WAV file, or a recording of the phrase read aloud by text to speech. The audio then plays instead of reading the phrase aloud. The words still go to translation and the chatbox.

On Settings → "Saved phrases", expand the audio settings for a phrase to see what plays. Without audio it says "No audio file. The phrase is read aloud." Choosing another file or recording again replaces the audio. "Remove" deletes it, and the phrase is read aloud again.

#### Choose a WAV file

1. In the phrase's audio row, press "Choose file" and choose a WAV file.
2. The row shows the file's name and how many seconds it plays.

- Only WAV files of up to 30 seconds can be used: mono or stereo, 8 to 192 kHz, with 8, 16, 24 or 32-bit samples. To use a sound in another format, such as MP3, save it as WAV in an audio editor first.
- ASTAROT keeps a copy of the file in the `saved_phrases` folder, in the same folder as the settings file (`config.json`). Moving or deleting the file you chose later does not change the phrase's audio.

#### Record the phrase

"Record" records the phrase as text to speech reads it now: in the voice and with the settings you use, in "Your language" under Settings → "Translation" → "Languages of the default workflow" (or the running saved workflow's language), and with the words as you wrote them. Nothing plays while it records, and nothing reaches VRChat.

1. Turn on "Text to speech (TTS)" on the control panel.
2. In the phrase's audio row, press "Record". It cannot be pressed until the phrase has words.
3. The row shows each step, such as "Recording: reading the phrase aloud…". When it ends, the row says that the recorded voice plays instead of reading the phrase aloud.

"Stop" ends the recording and keeps nothing. The audio the phrase had before stays. Turning off "Text to speech (TTS)" ends the recording the same way.

- When "Speak through voice conversion" under Settings → "Text to speech (TTS)" → "More settings" is "On", the recording keeps the voice converted with the voice model chosen under Settings → "Voice changer (RVC)". A voice whose terms do not allow a voice changer is kept as it is. In this case, turn off "Voice changer (RVC)" on the control panel while you record: the recording converts the voice on its own.
- The voice for the phrase's language has to be ready. Wait until "Text to speech (TTS)" has started before you record.
- One phrase is recorded at a time, and a recording can be up to 30 seconds long.
- If you change the phrase's words after recording, the row says so. The audio keeps the old words until you record again.

#### When the audio plays

- The audio plays only when reading aloud would: while "Text to speech (TTS)" is on, ASTAROT's audio output is not muted and "Chat voice" is not "Off / silent send". When the translation output feeds the speech node, the same audio plays in place of the translation.
- It plays as it is and never goes through the voice changer, even when "Speak through voice conversion" is "On". For a converted voice, record the phrase with that setting "On".
- "Stop speech" stops it, as it stops reading aloud.
- A phrase with audio and no words plays only the audio. Nothing appears in the conversation log or goes to the chatbox. If the audio cannot play, for example while text to speech is off or the output is muted, a notice says which phrase did not play and why.
- In the tray's control panel, a phrase with only audio shows the name of its file, or the words it was recorded from.

### Hotkeys

Choose Hotkeys in the sidebar to see the list of shortcuts. To change a shortcut or check for conflicts, open Settings and choose Hotkeys. If two actions share a key, change one of them.

Under Settings → "Hotkeys" you can assign keys to the actions below. Stop and mute controls are at the top. Open "More settings" for the language shortcuts.

| Action | What it does |
|---|---|
| Open quick chat | Opens the Quick Chat window |
| Toggle ASTAROT visibility | Minimizes the main window; the same key brings it back |
| Toggle Translation, Mic input, Listening | Flips the switch of the same name on the control panel |
| Swap my language and the first target | Exchanges the two languages and keeps the other targets |
| Next language preset and translator | Cycles through presets 1, 2 and 3 with their translators. This can change which service receives text. |
| Stop mic input, listening, translation and speech | Also clears queued speech. Voice changer and chat reading keep running. |
| Stop speech | Stops speech and clears the queue |
| Stop all | Brings the confirmation to the front. Nothing stops until you confirm. |
| Mute or unmute ASTAROT's audio output | Works like the speaker button in the bottom bar of the workflow editor |
| Toggle Text to speech (TTS), Voice changer (RVC) | Flips the switch of the same name on the control panel |
| End the Talk AI conversation | Ends an open Talk AI conversation (no hotkey starts one) |
| Stop the Talk AI answer | Stops the answer the Talk AI is speaking now |
| Done speaking (vLLM-Omni) | Ends your turn when talking with a vLLM-Omni server |
| Resume the proxy conversation | Resumes a paused Talk AI proxy conversation |

The keys that send saved phrases are not assigned on this page, but beside each phrase under Settings → "Saved phrases".

Both language keys normally change the preset selected in Settings. In a running saved workflow they change the presets used by all inputs for this run only. For example, if your mic uses 1 and listening uses 2, the next presets are 2 and 3. A shared preset swaps languages only once. If any translator cannot handle the languages, nothing changes. Stop or restart the workflow to restore its saved languages.

Hotkeys are paused while the "Hotkeys" or "Saved phrases" page of the settings is open, so they do not fire while you assign them.

On Wayland, a window minimized with the visibility hotkey comes back with the same key. Only KDE (KWin) can bring it in front of other windows.

## Check that it works

Open Quick Chat and send a test message. Check that it appears in the conversation log. For a saved phrase, press its key and check that it appears in the conversation log. For a phrase with audio, turn on "Text to speech (TTS)", press its key and check that you hear the audio where you hear text to speech.

## Troubleshooting

If a key does not work, leave the "Hotkeys" and "Saved phrases" pages (or close the settings) and check its assignment. On Linux, see the Wayland notes above.

If a phrase's audio does not play, check that "Text to speech (TTS)" is on, that ASTAROT's audio output is not muted and that "Chat voice" is not "Off / silent send". If a recording or a file is refused, the message in the phrase's audio row says what to change.
