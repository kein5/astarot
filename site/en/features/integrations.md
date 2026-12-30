# OBS and WebSocket

You can pass translations and captions to streaming software or your own tools. Both the OBS browser source and WebSocket server are under Settings → "Advanced" and start off. Turn on the one you need, copy its URL and paste it into OBS or your WebSocket client (by default both accept connections only from the PC running ASTAROT, `127.0.0.1`). To name a speaker, open their message in Log and press the pencil beside their letter.

![OBS Browser Source URL and display settings](/screenshots/en/advanced.webp)

## What you need

Prepare OBS or a tool that can connect to a WebSocket server. For connections from another PC, have the certificate and key described below ready.

## Steps

### Show captions in a stream (OBS browser source)

::: warning Before you go live
The new OBS caption filtering and TXT output described below are development build features. In the stable release (v0.12.0), OBS may show the original text if translation fails.

Make a private test recording and check what appears on screen before you go live.
:::

By default OBS receives only translations of your final microphone speech. No translation means no caption, even if the translator returns the original on failure.

Allow typed messages, other voices and OCR separately in Advanced. Reload existing browser sources after updating.

1. Turn on "Enable OBS Browser Source".
2. Press the copy button on the "OBS URL" row in the app to copy the URL, including its key. With the default host and port, it has the form `http://127.0.0.1:2232/obs?token=<key>`. The key is masked on screen but included when copied.
3. In OBS, add a "Browser" source and paste the URL.

If you already use an OBS browser source, copy the URL from the app again and replace the URL in OBS. URLs without the key no longer work. Keep the copied URL private: its key grants access to conversation messages.

You can change the maximum number of messages, display time, fade-out time, font size and color, and the outline.

### Read the latest translation from a text file

1. Under Advanced, turn on "Write OBS captions to a text file" and copy the caption file path. You can leave the browser source and WebSocket server off.
2. In OBS, add Text (GDI+) on Windows or Text (FreeType 2) on Linux. Select the option to read from a file and paste the path. Leave chat log mode off.

ASTAROT replaces `obs/caption.txt` in the settings folder with the latest translation in UTF-8. The same permissions apply as for browser captions. The file empties when the display time expires, when you stop all or when you turn off the output. Keep the file outside synced folders. A power failure can leave text behind until the next start.

### Receive them in your own tools (WebSocket)

"Enable WebSocket server" sends translations and captions over WebSocket, for your own tools and similar apps. With the default host and port, the URL has the form `ws://127.0.0.1:2231/?token=<key>`; copy it with the copy button on the "WebSocket URL" row. It uses the same key as the OBS URL.

While the OBS browser source is on, the WebSocket settings cannot be changed. Turn the OBS browser source off first.

### Who spoke

When you allow other voices and [tell speakers apart](./transcription#tell-speakers-apart), OBS shows a letter above each translation.

Turn on "Show speaker names in OBS" to use assigned names. "Send the names given to voices" applies only to the general WebSocket feed.

### Use it from other PCs

From OBS or tools on other PCs, the connection is encrypted. For that you need a certificate and private key (PEM) for the LAN IP address of the PC that runs ASTAROT. Without a certificate, other PCs cannot connect.

![The WebSocket rows under Advanced](/screenshots/en/websocket.webp)

1. Enter the paths under "Certificate file" and "Private key file" and save. A pair that does not work is not saved, and the reason is shown.
2. Enter the LAN IP address of the PC that runs ASTAROT (for example `192.168.1.10`) under "WebSocket host (IPv4)" and save.
3. Copy the WebSocket and OBS URLs again. They now start with `wss://` and `https://`.

The PCs and OBS that connect must trust the certificate. If you made the certificate yourself, add its issuer's certificate on the PCs that connect. A private key with a passphrase cannot be used.

With the host set back to `127.0.0.1`, it works only on the PC that runs ASTAROT, without a certificate. If an earlier version had a LAN address set, the host goes back to `127.0.0.1` at startup and the app tells you.

::: warning Exposing it to other devices
Other devices on your network can then connect too. Change it only when you need to.
:::

### Record text to speech only once in OBS

Choose one path for the voice. If Desktop Audio already records it, leave out the extra voice source. To adjust its volume separately, use one of these paths.

#### Windows

- For playback through your headphones, add [Application Audio Capture](https://obsproject.com/kb/application-audio-capture-guide) for ASTAROT. Disable Desktop Audio for the same device under Settings → Audio. Capture game audio separately if needed. Check that Window Capture or Game Capture is not also capturing ASTAROT audio.
- If you use [VB-CABLE](../guide/windows-audio), use this path instead. Play TTS to CABLE Input and add CABLE Output once as an Audio Input Capture source. Remove any duplicate assignment under Mic/Aux. Leave "Listen to this device" off if it feeds a recorded output.

#### Linux

1. Set up the [managed virtual microphone](../guide/linux-audio) and unmute it when ready. Select "ASTAROT Managed Virtual Microphone" once as an [audio input](https://obsproject.com/kb/audio-sources) in OBS.
2. Remove duplicate Mic/Aux or application capture sources. If PipeWire also sends the voice to an output that Desktop Audio records, remove that duplicate route or exclude the output from the recording.

#### Check the recording on either system

In Advanced Audio Properties, set the voice source to Monitor Off. If you need to listen, use headphones on an output OBS does not capture.

Before going live, play one short phrase and watch the mixer. Mute the chosen source in OBS and repeat the phrase. In a test recording, the first phrase should play once and the second should be silent. If you hear both, check which other meter moves. Unmute the chosen source afterwards.

### Make a new key

If someone else may have seen a copied URL, press "Make a new connection key". After you confirm, the key changes and the old URLs stop working at once. Open WebSocket connections are closed too.

Afterwards, copy the WebSocket and OBS URLs again and set them in OBS and your tools.

## Check that it works

Translate a short microphone utterance and check the result in OBS before streaming.

## Troubleshooting

If the connection is refused, check that its server is on and copy the URL with its key from the app again.
