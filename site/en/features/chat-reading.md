---
route: chat-reading
---

# Chat reading (OCR)

Reads the text of chatboxes shown on the VRChat screen, so it can be logged or translated. The settings are under Settings → "Chat reading (OCR)".

## What you need

- The text recognition models: PaddleOCR's PP-OCR (Apache-2.0). They do not come with the app; download them from the settings ([Model downloads](../guide/models)). Models of your own cannot replace them.
- VRChat

### Supported environments

- Linux chat reading requires X11 or XWayland. It cannot capture a native Wayland window.
- Proton uses XWayland by default. We checked headset capture on Linux only with a stand-in for SteamVR.
- On Linux, reading was checked with VRChat under Proton on KDE Plasma (Wayland), on CachyOS. Other desktops such as GNOME, VRChat inside gamescope and VRChat on Wine's Wayland driver have not been checked.
- On Windows it captures the VRChat window and reads it. While SteamVR runs, it switches by itself to what the headset shows as well. The headset's reading area is set under "SteamVR headset reading area" and kept apart from the window's.

## Steps

### First steps

1. Under Settings → "Chat reading (OCR)", download the recognition models. Check the provider, license and size, then agree and download.

   ![Recognition model download options](/screenshots/en/chat-reading.webp)

2. Start VRChat.
3. Turn on chat reading on the control panel.

### Choose the source language

"Automatic (Japanese, English, Chinese and Latin scripts)" reads Japanese, English, Chinese and Latin-script languages with one model. Hangul, Cyrillic, Thai, Arabic and Devanagari need a separate model: choose that script and download its model. Arabic is less accurate for now.

### Narrow where to read

Drag the corners of the box in the preview to fit the chatbox. Use the sliders beside it for fine adjustments.

- "Reading area" is the part of the VRChat window to read. Enclosing only where chatboxes appear is faster and picks up less world text. The default is the whole window.
- "Only read chatbox-style text" reads only light text on a dark background, the way VRChat's chatbox looks. Turn it off if some chatboxes are not read; world signs and menus are then read too.

### Find each chatbox before reading it

With "Use the chatbox detector (recommended when installed)" on, ASTAROT's own detection model first finds each chatbox on the screen, then reads the text inside it. Fewer chatboxes are missed, and text on world signs is misread less often.

- You can do without this model. Chatboxes are then looked for within the reading area.
- The model is a YOLOX-Tiny (about 19 MB, MIT) published on [Hugging Face](https://huggingface.co/kein5/vrct-vox-chatbox-detector). It was trained on ASTAROT's own screenshots; it is not the upstream VRCT model.
- Download it from "Chatbox detector" on the same page after reviewing its terms and agreeing ([Model downloads](../guide/models)). The file is used only after its contents are checked against the published file (by its hash).
- The detector runs on your PC's CPU. Screen contents are never sent anywhere.
- The reading area and "Only read chatbox-style text" still apply when the detector is used.

### Stop

Turn off chat reading on the control panel.

## Check that it works

Open "Log" in the sidebar and check for text from a VRChat chatbox.

## Troubleshooting

### When it does not work

- "Window name" is `VRChat` by default. If your client has a different title, change it here.
- If it says the window was not found, see [Troubleshooting](../guide/troubleshooting).

See [Troubleshooting](../guide/troubleshooting) for fixes by symptom.
