# Quick Chat and hotkeys

Quick Chat is a small window for sending text while you stay in your game, and hotkeys switch features with a key press. Both are set up under Settings → "Hotkeys". A phrase you use often can be saved and sent with one key. Saved phrases are an experimental feature: turn on "Saved phrases" under Settings → "Experimental", then set them up under Settings → "Saved phrases".

![Settings → Hotkeys](/screenshots/en/hotkeys.webp)

## What you need

To open the small window with a key, set a hotkey under Settings → "Hotkeys". You can also open the window with the button on the main screen.

## Steps

### Send text from a small window (Quick Chat)

You can send text from the Quick Chat window without bringing ASTAROT's main window forward. It works even while the main window is minimized. While Quick Chat is open, it stays in front of other windows.

- To open it, assign a key to "Open quick chat" under Settings → "Hotkeys" → "More settings". No key is assigned at first. The "Open input window" button opens it too.
- Enter sends the text, and Shift+Enter adds a line break. With "Message send button" under Settings → "Design" set to "Show and disable sending using the Enter key.", Enter adds a line break.
- Esc closes it. Your draft is kept.

Translation, sending to the chatbox and speech work the same as when you send from the main window.

#### Linux (Wayland) notes

On native Wayland, keys are registered through the desktop's shortcut service (GlobalShortcuts portal). The first time, the desktop asks you to confirm when you close the settings.

- On desktops without this service, open Quick Chat with the "Open input window" button.
- Bringing the small window in front of the game with a shortcut works on KDE (KWin) only.
- Under XWayland, while you use another Wayland app, hotkeys may not reach ASTAROT and Quick Chat may not come to the front.

### Send a saved phrase

You can save up to 8 phrases and send each with its own key. They suit phrases you use again and again, such as a greeting or "I have no mic, I talk in text".

Saved phrases are still being tested. Turn on "Saved phrases" under Settings → "Experimental" first; the "Saved phrases" page then appears in the menu. While it is off, the keys do nothing, but your phrases and keys are kept.

- Under Settings → "Saved phrases", write the phrase in the fields "Saved phrase 1" to "Saved phrase 8". It is saved when you leave the field or press Enter. All are empty at first.
- Assign a key in the field under it, such as "Key for saved phrase 1", and that key sends the phrase. No key is assigned at first.
- A phrase you send works the same as text sent from the input box. It appears in the conversation log, and it is translated, sent to the chatbox and read aloud by the switches and settings you use then. It is read aloud only while "Text to speech (TTS)" is on, and in the changed voice while "Voice changer (RVC)" is on.
- A phrase is one line of up to 500 characters. VRChat's chatbox shows up to 144 characters.
- Pressing the key of an empty slot sends nothing, and a notice says which slot is empty.
- While "Hexagram overlay" is on under Settings → "Experimental", the saved phrases with text in them are also listed under the switches in the control panel. Pressing one sends it.

### Hotkeys

Under Settings → "Hotkeys" you can assign keys to the actions below. "Stop speech" and "Mute or unmute ASTAROT's audio output" are at the top of the page; the others are in "More settings". None has a key assigned at first.

| Action | What it does |
|---|---|
| Open quick chat | Opens the Quick Chat window |
| Toggle ASTAROT visibility | Minimizes the main window; the same key brings it back |
| Toggle Translation, Mic input, Listening | Flips the switch of the same name on the main screen |
| Stop speech | The same as "Stop speech" at the top of the main screen |
| Mute or unmute ASTAROT's audio output | The same as "Mute ASTAROT's audio output" at the top of the main screen |
| Toggle Text to speech (TTS), Voice changer (RVC) | Flips the switch of the same name on the main screen |

The keys that send saved phrases are not assigned on this page, but beside each phrase under Settings → "Saved phrases".

Hotkeys are paused while the settings are open, so they don't fire by accident.

On Wayland, a window minimized with the visibility hotkey comes back with the same key. Only KDE (KWin) can bring it in front of other windows.

## Check that it works

Open Quick Chat and send a test message. Check that it appears in the conversation log. For a saved phrase, press its key and check that it appears in the conversation log.

## Troubleshooting

If a key does not work, close the settings and check its assignment. On Linux, see the Wayland notes above.
