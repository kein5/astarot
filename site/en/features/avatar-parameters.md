# Avatar parameters

ASTAROT can send your own avatar in VRChat whether speech is being read aloud and with which emotion, and whether translation and the voice changer are on. The buttons of your avatar's menu can switch translation, text to speech and the single-line captions, and choose the languages. This is an experimental feature: it is under Settings → "Experimental" → "Link with your avatar's parameters", and off at first.

## What you need

- An avatar with parameters made for ASTAROT, named as in the table below. An avatar without them ignores the values.
- For the avatar's buttons: VRChat running on your PC, and OSCQuery on (Settings → "Advanced"). Sending works without them.

## Steps

1. Under Settings → "Experimental", turn on "Link with your avatar's parameters". It is off at first. Its settings appear under it.
2. Turn off the parts you do not use: "Send speech", "Send the app's state" and "Let the avatar's buttons work ASTAROT".
3. If your avatar uses other names, change the names under each part so that they match. An empty name turns that value off.

<!-- writing-exempt-start: the emoji is the value's example -->

| Value | Name at first | Type | What it means |
|---|---|---|---|
| Speaking | `ASTAROT/Speaking` | Bool | On while text to speech is heard |
| Emotion | `ASTAROT/Emotion` | Int | The number of the first Irodori-TTS emoji in the text read aloud (😊 is 32), 0 without one |
| Translating | `ASTAROT/Translating` | Bool | On while translation is on |
| Voice changer | `ASTAROT/RVC` | Bool | On while the voice changer is running |
| Button: translation | `ASTAROT/Toggle/Translation` | Bool or int | Switches translation |
| Button: text to speech | `ASTAROT/Toggle/TTS` | Bool or int | Switches text to speech |
| Button: single-line captions | `ASTAROT/Toggle/Captions` | Bool or int | Switches the single-line captions in VR |
| Buttons: your language | `ASTAROT/Lang/Mine/<tag>` | Bool or int | Chooses your language, such as `ASTAROT/Lang/Mine/ja-JP` for Japanese |
| Buttons: their language | `ASTAROT/Lang/Theirs/<tag>` | Bool or int | Chooses the other person's language, such as `ASTAROT/Lang/Theirs/en-US` for English |

<!-- writing-exempt-end -->

The emotion's numbers follow the list of emojis Irodori-TTS reads, so the same emoji in your text gives your voice its style and your avatar its expression. A button works once each time it goes from off to on, as a button of the avatar's menu does. What your avatar sends while it loads does nothing.

## Check that it works

With the link on, read a short text aloud with an emoji such as 😊 and look at your avatar's parameters in VRChat's OSC debug view. Then press one of the avatar's buttons and check that the switch changes on ASTAROT's main screen. <!-- writing-exempt: the emoji is the example to read aloud -->

## Troubleshooting

- If the avatar's buttons do nothing, check that VRChat runs on the same PC and that OSCQuery is on under Settings → "Advanced".
- If a language button does nothing, check that its name ends with a language tag ASTAROT knows, such as `ja-JP` or `en-US`.
