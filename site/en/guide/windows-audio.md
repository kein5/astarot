---
route: windows-audio
---

# Windows audio route

For VRChat to hear speech or your changed voice, ASTAROT's audio has to reach VRChat's microphone input. On Windows the app cannot create a virtual microphone, so you install a virtual cable. This page uses [VB-CABLE](https://vb-audio.com/Cable/) as the example.

VB-CABLE is a VB-Audio product and has nothing to do with ASTAROT. Check its terms on its download page.

## Install the virtual cable

Check the cable detection result above the installation steps. Follow the signal path on screen to check which device feeds the virtual microphone.

Open the virtual microphone guide with "Check the virtual microphone" under Settings → "Text to speech (TTS)" (or from First-run setup). It shows how to install a cable, finds the cable once it is installed, checks it with a test sound and shows which microphone to choose in VRChat. If you only use translation and captions, you do not need a virtual cable.

1. Download VB-CABLE from its page and install it as the page describes.
2. Restart your PC after installing it.

It adds "CABLE Input" to your output (playback) devices and "CABLE Output" to your input (recording) devices. Whatever plays into CABLE Input comes out of CABLE Output.

## Connect it to VRChat

1. In ASTAROT, choose "CABLE Input" as "Output device" under Settings → "Text to speech (TTS)", and save. If it is missing, press "Refresh devices".
2. In VRChat, choose "CABLE Output" as your microphone.
3. Turn on text to speech on the control panel. Send a short line and check that the microphone meter moves in VRChat.

The voice changer (RVC) plays your changed voice to the same "Output device". Windows mixes the speech and the changed voice into the cable. Do not send your microphone straight into the cable with Windows' own settings as well.

The list of output devices shows WASAPI devices only. If an earlier version saved an MME or DirectSound device, it stays in the list and keeps working while the device is there.

::: warning Do not pick the cable's recording end as an input
If "Input to forward" for the voice changer is "CABLE Output", it does not start, because your voice would loop back to you. Realtime captions do not read the cable that carries your voice either. A cable you use for something else can be captioned.
:::

## Hear it yourself

"Hear it on my speakers" under "Text to speech (TTS)" → "More settings" → "Monitor" also plays what goes to VRChat on your own speakers or headphones ([Hear it yourself](../features/tts#hear-it-yourself)).

## Mute

### Mute from the workflow editor

In the workflow editor, select the speaker button next to "Stop all" in the bottom bar. "Mute ASTAROT's audio output" mutes speech, converted voice and Talk AI answers on all Windows outputs, including headphones and speakers. Microphone recognition continues.

## Check with a test sound

Under Settings → "Text to speech (TTS)", press "Check the virtual microphone" and then "Play the test sound". A short sound is played into "CABLE Input", and a meter shows how loud it comes out of "CABLE Output". The guide also says whether it arrived.

- If VRChat already uses "CABLE Output" as your microphone, other players hear the test sound too.
- No test sound plays while the voice is muted.
- The sound recorded for the check is only measured for its level, never kept.

## When it does not work

See [Troubleshooting](./troubleshooting#vrchat-does-not-hear-the-speech).
