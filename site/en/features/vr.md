# Captions and VR

Open Settings → "Captions and VR". If "Where" is set to "VR" and desktop captions are off, expand "More settings" to find "Show captions on the desktop".

| Feature | Use it to | Needs |
|---|---|---|
| Caption overlay | show captions in your VR view | SteamVR |
| Desktop caption overlay | show captions above VRChat when you play without a headset | Windows or Linux (AppImage) |
| Launcher on your wrist | turn workflows, inputs and outputs on and off inside VR, adjust the captions, and read the log | SteamVR and two controllers |

## What you need

Use the table above to check what you need for the display you want to use.

## Steps

### Show captions in VR (caption overlay)

Open Settings → "Captions and VR" to adjust the VR overlay. Send sample text to check its position in your headset.

![Settings → Captions and VR](/screenshots/en/vr.webp)

- Switch between "Single line" and "Multiple lines". "Single line" shows only what is heard in the game audio; "Multiple lines" also shows what you say and what chat reading finds.
- Adjust position and rotation, opacity, size, display time and fade-out time.
- Under "Tracker", choose whether the captions follow the HMD (your headset), the left hand or the right hand.
- "Send sample text to the caption overlay" shows how it looks.
- "Show only translated messages" hides the original text and shows only the translation.

### Show captions over the screen (desktop caption overlay)

Turn on "Show captions on the desktop" under Settings → "Captions and VR" → "Desktop caption overlay". The lines of the message log are drawn above other windows.

![Captions at the bottom of the screen. Two other speakers are marked A and B, and your own words are blue](/screenshots/en/captions-on-screen.webp)

The background is a drawing for this page. In use, the captions sit above whatever is on your screen, such as VRChat.

![The desktop caption overlay section of Settings → Captions and VR](/screenshots/en/desktop-captions.webp)

- Your own words (microphone or typing) are blue and the other side's (speakers or chat reading) are purple, the same colours as the message log. The coloured bar beside each line sits at the right for your own words and at the left for the other side.
- When [telling speakers apart](transcription#tell-speakers-apart) is in use, a game audio caption starts with a letter for who spoke (A, B, …) and each person gets their own colour (purple, amber, green, rose, then the same colours again from the fifth person).
- You can click through the captions to the window underneath, and they never take keyboard input away from it.
- You can change where they appear (bottom or top of the screen), the text size, the display duration and how dark the background is.
- "Show only translated messages" applies to these captions too.
- They do not appear above an app in exclusive full screen (a mode in which the app takes over the whole display). VRChat's full screen is a borderless window, so they do appear there.

### Use the launcher on your wrist

We have not verified the launcher with a real headset.

1. Start ASTAROT and SteamVR. The launcher is on from the start. If you turned it off, turn on "Show a launcher on your wrist" under Settings → "Captions and VR".
2. In VR, look at your left wrist. The launcher has two rows of icons. Point at one with the right controller to see its name and state.
3. Pull the trigger on the first icon of the upper row. A panel with your workflows opens in front of you.
4. Point at a workflow and pull the trigger to turn it on or off. Under the name of the one that is on are the icons of its inputs and outputs. An icon has its color while that part runs. Tilt the stick to scroll a long list.
5. To close the panel, press the close button at its upper right or the same icon again. If the panel is behind you, the first press on the icon brings it back in front of you, and the next one closes it.

The other icons of the upper row open the log, the memory in use, the settings and the notifications in the same panel. The red square is "Stop all", which asks first.

The lower row has your inputs on the left and your outputs on the right. An icon has its color while it is on.

| Icon | What the trigger does |
|---|---|
| Microphone, Speaker listening, Chat reading | Turns the input on or off. If something is missing, the notifications say what. |
| Text to speech (TTS), Voice changer | Turns the output on or off, in the same way. |
| VRChat chat send | Turns "Send message to VRChat" on or off. The first time, turn it on under Settings → "VRChat" on the desktop. Until then, the notifications say so. |
| Caption overlay | Hides the captions for now, or shows them again. If both captions are off, the settings open. |

In the settings of the panel you can move the captions, change their size, set the volume of text to speech and choose the language preset. Changes to the captions show at once with a sample line.

- People around you can see the chat, and they hear the speech and the changed voice when these go to your virtual microphone. The switches act at once, without asking.
- Turning a workflow off, or turning one on while another is running, asks first, as on the desktop.
- VR starts the workflow as you last saved it. Save your edits on the desktop first.
- The game gets the trigger and the stick too, so what you hold in the game may react while you point at the panel.
- While a saved workflow is on, change its language preset in the node graph on the desktop.
- If you do not need the launcher, turn off "Show a launcher on your wrist" under Settings → "Captions and VR".

## Check that it works

For the VR overlay, send sample text. For the desktop overlay, check that a new line in the conversation log appears above the other windows.

## Troubleshooting

If captions are missing, check that the matching overlay is enabled and that you are using a supported environment.
