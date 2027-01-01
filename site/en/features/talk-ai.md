---
route: talk-ai
---

# Talk AI

Open Settings → Experimental and turn on Talk AI. If Experimental is missing, select More pages. This adds the Talk AI page and a separate switch for proxy conversation. Neither switch starts a conversation. Turning Talk AI off ends either kind of conversation.

- **Direct conversation.** ChatGPT Plan receives your words as text. Other services receive microphone audio and instructions. Sharing screen images requires separate consent.
- **Proxy conversation.** ASTAROT sends the service a transcript of recent speech around you, along with the names you answer to and your note. It sends no microphone audio or screen images.

Charges depend on your plan with the service.

## Start a conversation

1. Open Settings → Talk AI. Under "AI service", choose a service. For ChatGPT Plan, sign in as described below. Otherwise, enter the API key or server address. For Gemini Live, enter the model name too.
2. Under "Conversation use", select "Game", "Stream" or "Game and stream".
3. Choose a device under "Game output" or "Stream output". If you selected both uses, choose a device for each. Both default to "System output".
4. Select "Start conversation". Check the service address and each device. Other people may hear answers through a virtual microphone. ASTAROT also asks for confirmation when it cannot verify that an output is local. This includes all Windows outputs. In either case, screen sharing is unavailable. If you agree, select "Allow others to hear answers through these outputs".
5. Select "Agree and start". To end the conversation, select "End conversation" on the band at the top of the window.

On Linux, if the output changes before you connect, check the new device and confirm again. If ASTAROT cannot identify the output, it will not connect. Check your audio settings, then leave the Talk AI page and reopen it.

### Use your ChatGPT plan

Under "AI service", choose ChatGPT Plan. Select "Allow ChatGPT Plan in Talk AI", then "Sign in with ChatGPT". If Windows asks which app to use, choose another browser for this sign-in. Sign in through your browser. You do not need an API key.

Once connected, speak or enter text in "Message to Talk AI" and select "Send". To include one image with your next message, select "Attach one screen image" and confirm the capture. If you reach your plan limit, the conversation stops. ASTAROT never switches to a paid API automatically.

### Show the AI's avatar

Before starting the conversation, go to "The AI's avatar" and select "Choose a VRM file". Choose a model you have permission to use and turn on "Show the AI's avatar during a conversation".

### Share your screen

These steps are for continuous sharing. ChatGPT Plan accepts only one image per request, as described above.

1. Choose a service that accepts images and use local outputs for all answers. For vLLM-Omni, turn on "Allow screen sharing with this server" if the model accepts images.
2. Before starting the conversation, go to "Screen sharing" and choose the type of screen under "Screen to show". You can also change this choice while connected, before sharing starts.
3. Start the conversation as described above. Once connected, select "Start screen sharing".
4. Check the destination, source, interval and picture size. Select "Agree and share". If your system asks, choose the window or monitor to share.

Cancelling the system picker or stopping screen sharing ends the conversation.

### Review a reply for VRChat

In a direct Gemini Live conversation with local playback, share the VRChat window. On Wayland, choose that window each time. Images go out while you speak. You can separately allow large scene changes during silence after the first image. Stopping sharing ends the conversation.

1. On the Talk AI page, check the local OSC address, port and notification sound. Allow OSC for this conversation. Leave chatbox sending enabled in VRChat settings.
2. Select "Request a draft for my next question" and ask for a short reply. Check the text for private details. Discard it, or edit it and review the result.
3. Select "Send this message to VRChat" within a minute of the draft appearing. A successful send means the computer wrote a UDP packet. Check VRChat for the message. ASTAROT never retries automatically.
