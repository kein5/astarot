# Avatar parameters

ASTAROT can send your own avatar in VRChat whether speech is being read aloud, whether translation and the voice changer are on, and whether a Talk AI proxy conversation is on. The toggles of your avatar's menu can turn translation, text to speech and the single-line captions on and off, and choose the languages. This is an experimental feature: it is under Settings → "Experimental" → "Link with your avatar's parameters", and off at first.

## What you need

- An avatar with parameters made for ASTAROT, named as in the table below. An avatar without them ignores the values. To add status badges and phrase buttons with a ready-made Unity package, see [Avatar Link](./avatar-link).
- For the avatar's toggles: VRChat running on your PC, and OSCQuery on (Settings → "Advanced"). Sending works without them.

## Steps

1. Under Settings → "Experimental", turn on "Link with your avatar's parameters". It is off at first. Its settings appear under it.
2. Turn off the parts you do not use: "Send the app's state", "Let the avatar's toggles work ASTAROT" and "Show the proxy conversation on your avatar".
3. If your avatar uses other names, change the names under each part so that they match. An empty name turns that value off.

| Value | Name at first | Type | What it means |
|---|---|---|---|
| Speaking | `ASTAROT/Speaking` | Bool | On while text to speech is heard |
| Translating | `ASTAROT/Translating` | Bool | On while translation is on |
| Voice changer | `ASTAROT/RVC` | Bool | On while the voice changer is running |
| Proxy conversation | `ASTAROT/Proxy` | Bool | On while a Talk AI [proxy conversation](./talk-ai-proxy) is on, from when it is ready until it ends, also while it holds back, is muted or is paused by its limit |
| Toggle: translation | `ASTAROT/Toggle/Translation` | Bool, int or float | Turns translation on and off |
| Toggle: text to speech | `ASTAROT/Toggle/TTS` | Bool, int or float | Turns text to speech on and off |
| Toggle: single-line captions | `ASTAROT/Toggle/Captions` | Bool, int or float | Turns the single-line captions in VR on and off |
| Toggles: your language | `ASTAROT/Lang/Mine/<tag>` | Bool, int or float | Chooses your language when it turns on, such as `ASTAROT/Lang/Mine/ja-JP` for Japanese |
| Toggles: their language | `ASTAROT/Lang/Theirs/<tag>` | Bool, int or float | Chooses the other person's language when it turns on, such as `ASTAROT/Lang/Theirs/en-US` for English |

A switch follows its toggle: when the toggle turns on, the switch turns on, and when it turns off, the switch turns off. When your avatar loads, its toggles set the switches as they are on the avatar. An int counts as on when it is not 0, and a float when it is 0.5 or more.

## Choose a phrase from the avatar menu

In the Avatar Link node, enter up to 32 phrases under "Workflow phrases". Enable the node, confirm the link and apply the workflow. With avatar controls on, choosing a number in the Expression Menu sends the matching phrase through the workflow as typed text. Leave unused slots blank. The avatar must return `ASTAROT/Phrase` (Int) to 0 between selections of the same number.

While the node runs, `ASTAROT/Alive` (Int) changes about every two seconds. With state updates on, `ASTAROT/TTS` (Bool) turns on during synthesized speech and off when playback ends.

## Check that it works

With the link on, read a short text aloud and look at your avatar's parameters in VRChat's OSC debug view. Then turn one of the avatar's toggles on and off, and check that the switch follows on the control panel.

## Troubleshooting

- If the avatar's toggles do nothing, check that VRChat runs on the same PC and that OSCQuery is on under Settings → "Advanced".
- If a language toggle does nothing, check that its name ends with a language tag supported by ASTAROT, such as `ja-JP` or `en-US`.
