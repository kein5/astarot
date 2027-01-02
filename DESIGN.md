---
name: ASTAROT Design
description: A quiet dark workspace for connecting speech, translation and voice nodes.
colors:
  primary: "#a47af5"
  primary-hover: "#b897f7"
  focus: "#d9c8fc"
  canvas: "#261633"
  rail: "#1c0f27"
  surface: "#332341"
  border: "#4e3d5d"
  field-border: "#877a94"
  text: "#fafafc"
  secondary-text: "#cfc4d6"
  description-text: "#aba0b5"
  state-active: "#b797f8"
  state-warning: "#d4a162"
  state-failed: "#e4938e"
  speaker-a: "#cf86e6"
  speaker-b: "#e6a84a"
  speaker-c: "#5fcf8c"
  speaker-d: "#ee7f95"
  readout-rule: "#a47af5"
typography:
  description:
    fontSize: "12px"
    fontWeight: 400
  readout:
    fontSize: "13px"
    fontWeight: 500
  body:
    fontFamily: "Configured UI font, verified download for the UI language, system fonts"
    fontSize: "14px"
    fontWeight: 400
  item-label:
    fontSize: "14px"
    fontWeight: 500
  subheading:
    fontSize: "15px"
    fontWeight: 600
  body-large:
    fontSize: "16px"
    fontWeight: 400
  title:
    fontSize: "18px"
    fontWeight: 600
  heading:
    fontSize: "20px"
    fontWeight: 600
  display:
    fontSize: "24px"
    fontWeight: 600
rounded:
  hairline: "2px"
  small: "4px"
  control: "8px"
  dialog: "12px"
  group: "12px"
spacing:
  xsmall: "4px"
  small: "8px"
  medium: "16px"
  large: "24px"
  section: "40px"
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.canvas}"
    rounded: "{rounded.control}"
    height: "40px"
  button-primary-hover:
    backgroundColor: "{colors.state-active}"
  env-readout:
    backgroundColor: "{colors.surface}"
    borderLeft: "3px solid {colors.readout-rule}"
    rounded: "{rounded.control}"
  input:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
    rounded: "{rounded.control}"
    height: "40px"
---

[日本語版](#astarotのデザイン日本語版)

> The code and the maintainer's latest decisions come first, and this document follows them (decided on 2026-12-22). When a screen and this text differ, check both and correct this text. A rule marked "decided on" with a date can be ahead of the code until the change that builds it is merged. It covers the CPUI screens in `native/app` and `native/ui`, and their UI kit `segal-cpui` from crates.io. The screens of 0.8.x are in the [archived source](https://github.com/kein5/astarot/tree/24c0f2a1a577655115b1660f3467e58bf420b2f9).

## Overview

**Conversation and audio controls come first**

Conversation and audio control take precedence over visual effects. Keep familiar settings and native window controls. The maintainer chose the redesign on 2026-10-30 and its dark plum and lilac colors on 2026-11-18. Graphite has been the default theme since 2026-12-23. Saved Lilac settings now select Indigo. Since 0.9.0, ASTAROT ships only the CPUI app, for desktop and VR (ADR-021).

**What every screen keeps.** A screen keeps the policy, the colors, the roles, the names and the way settings save (ADR-021, section 2, item 3):

- the policy in Principles and in the Do's and Don'ts
- the palette and contrast rules in Colors
- the roles in "Roles in settings"
- the one name that each feature, stop and mute has
- the rule that every setting saves by itself

**Key Characteristics:**

- The node graph fills the main window. A deeper background separates it from the sidebar.
- The theme's accent color identifies primary actions, selected navigation and keyboard focus.
- Shared rows and controls make TTS, RVC and model downloads feel part of the same application.

## Principles

**The layout explains, not the text (#614).** What a part of the screen is, what it belongs to and what state it is in are shown by where it sits and by its shape, size, color and motion. A secondary label or a line of explanation is added only where the layout cannot carry the meaning. A longer explanation goes in a tooltip that opens on the pointer and on keyboard focus, and its words stay in the control's accessible name or description.

This takes away no word that carries a meaning. A control keeps its name, a readout still states its condition in words, consent stays visible, and color never says something alone.

### Hints

A general description in settings is a hint. A small information mark follows the item label, and the words are in a tooltip. The tooltip opens while the pointer is on the label and while the row's control has keyboard focus. The mark of a heading takes focus itself. Where the control goes under its label, the tooltip opens above the label so that it does not cover the control.

The words stay the control's accessible description.

### What stays on screen

What must be seen before acting is never only in a tooltip:

- consent and license text before a download, and a voice's credit terms
- a warning, a reason for a failure, and what a disabled action waits for
- the value in use and the state of this session, shown as a readout
- what leaves the PC, and what a switch changes besides its own feature

The last item is one sentence under the label. Its details are the hint after that sentence, and the control is described by the sentence, then the details. The usage data, the services that text or sound is sent to, and the experimental features are written this way.

A row takes the name of the thing it holds. The button's own name and tooltip say what pressing it does. A note that matters only to those who use a feature is shown while the feature is on.

## Colors

The default theme is Graphite, made from the base color `#1F1F22` and the accent color `#9AA8F0`. Every theme but Lilac is derived from the palette of Lilac, so this section describes that palette and names the colors as they are in Lilac.

The palette of Lilac comes from the three ASTAROT brand colors (`docs/brand/astarot/`): Dark Plum `#261633`, Lilac `#A47AF5` and Off-White `#FAFAFC`. Where the brand has a color that fits a role, the token takes that color as it is. Where it has none, the token is Dark Plum or Lilac with only its lightness changed. Its OKLCH hue stays within 3° of that brand color's (Dark Plum 308°, Lilac 297°), and its chroma does not exceed the brand color's. So no derived color leans toward another hue or is more vivid than its source.

| Token | From the brand |
|---|---|
| `canvas` | Dark Plum |
| `rail` | Dark Plum, darker |
| `surface`, `border`, `field-border` | Dark Plum, lighter |
| `primary`, `readout-rule` | Lilac |
| `primary-hover`, `state-active`, `focus` | Lilac, lighter |
| `text` | Off-White |
| `secondary-text` | The grey that outlines the color swatches on the brand board |
| `description-text` | The subtitle of the dark horizontal logo |
| `state-warning`, `state-failed` | None; see "Colors with a meaning of their own" |
| `speaker-a` to `speaker-d` | None; see "Colors with a meaning of their own" |

### Steps and themes

The app takes its colors from two scales of ten steps, one from the theme's accent color and one from its base color. Each role takes one step. In the theme Lilac the two colors are Lilac and Dark Plum. The other dark presets, Graphite among them, and the user's own two colors derive their steps from Lilac's: each step keeps its lightness and takes the hue of the new color. [Segal theme for CPUI](docs/design/components/segal-theme.md) lists the steps, the roles and the tests. Graphite remains the default. The Design page shows six dark presets under Dark and six light presets under Light. A check mark identifies the selected theme. Custom colors follow both groups. ASTAROT saves Diurnal as `diurnal` and migrates the old ID `paper` when it loads settings.

The front matter holds the values of the theme Lilac, which are also those of the user guide. One differs in the app: the primary fill under the pointer is `state-active` (`#b797f8`). The user guide takes `primary-hover` from here.

Use the outermost neutral step for the graph and the canvas for settings, the deeper rail for navigation, and raised surfaces for fields and groups. Do not build heavy cards. Labels and the switch's position also say whether something is on.

### Colors with a meaning of their own

The brand has no warning or error colors. Warning and failed keep amber and red, the hues that carry their meaning, since a lilac or plum one would read as the active state. They take the OKLCH lightness of the active lilac (0.74) and a lower chroma (0.10), so the three readout states carry the same weight and Lilac stays the most vivid of them.

Four speaker colors keep their hues in every theme (#1036): purple, amber, green and rose, in the order the voices speak. Words always say who spoke, so a voice is never told apart by color alone. Resources uses the four among its colors for features.

The node graph has fixed colors for what a port carries: teal for audio and purple for text. A running node is green.

Red words on no fill mark an action that stops or removes something.

### Contrast

Contrast is WCAG 2.x, measured on the canvas, the surface and the rail. Text, secondary text, description text, the three state colors and the four speaker colors reach 4.5:1 or more. Lilac reaches 4.5:1 on the surface. Text on a Lilac fill is Dark Plum (5.4:1), because white on Lilac is only 3.1:1. The focus ring reaches 3:1.

A field's border (`field-border`) is also the only edge of an outlined control, such as a switch's track or an outline button. It reaches 3.5:1 against the surface, the field's own fill, and 3:1 against every other ground a field sits on. The brand board's label grey (`#777082`) reaches only 3.04:1 on the surface, so the field border is Dark Plum made lighter instead. Hairlines between regions (`border`) may stay below 3:1.

A color that misses these numbers is fixed by its lightness and keeps its hue.

## Typography

Keep the user's configured UI font and UI size. At startup CPUI looks for the recommended family installed for the UI language, then a verified download, then the system default. Only the download dialog in Appearance can start a font download, after consent.

Text in the app takes the eight sizes in the front matter's `typography` (#568): 12, 13, 14, 15, 16, 18, 20 and 24px at 100%. They scale with the UI size, from 40% to 200%. A size in between moves to the nearest step and is not added. The pages inside VR take the same sizes.

A path shown as text and a field for a path are in the monospace face. Its backslash stays a backslash where a Japanese UI face draws it as ¥ (#1535). The tooltip shows the whole path.

## Layout

### Main window

The main window opens on the node graph. Settings, with Resources among its pages, opens in the same window. A row of the workflow list leads back to the graph, so settings has no button for that (decided on 2026-12-23). The bottom bar stays in both.

Where no decision says otherwise, the graph works as the one in ComfyUI does (decided on 2026-12-22).

The main window has no message box. Typed messages go through Quick Chat or the control panel.

Separate the sidebar and graph with space over a darker background. Reserve outlines for interaction states.

### Sidebar

Keep the sidebar toggle at the top left, above the workflow heading. Use the same sidebar icon and hit area when expanded and collapsed. Open the graph from a workflow row. Put Log just above the separator at the bottom. Group Models, Hotkeys, Resources and Settings below one Segal separator at the bottom. Each opens a dialog over the current screen. Models opens the same catalog as the link in Resources. Hotkeys lists the bindings. Edit them on the Hotkeys page in Settings.

A workflow has a row of one line, 52px tall at 100%. It shows a mark for the state, the name and the switch. The row, the mark and the switch keep their size and place in every state. Show the grip and position only during a move.

| State | Mark |
|---|---|
| Off, or stopped with nothing to put right | Pale ring |
| A workflow that is on and has nothing running | Orange ring |
| On its way to run | Turning arc |
| Running | Green ring with a dot |
| Held back for a reason that can be put right | Orange ring with "!" |
| Could not start, or state unknown | Red ring with "×" |

The rows, the node cards, the details of a node and the name above the canvas share these marks (decided on 2026-12-23). The shape tells the state and the color repeats it. Orange is the warning color and red the failed color. Capturing audio has no mark. The words of the state, the reason for a problem, a pending change and the node counts stay in the tooltip and accessible name.

Keep workflow switches on the row at every scale. Extend the background through the switch for selection, hover, keyboard focus and press.

### Node cards

A closed card already tells what is chosen, whether the node runs and, if it is stopped, why. Every kind of node has the same card: a header with its icon, name and switch, one line of status, and its ports. Only the words of the status line, the ports and the settings an open card lists differ.

The status mark is one of the [marks of the sidebar](#sidebar). A missing connection or setup and pending consent have the "!", and the status line gives the reason. Keep the full state in the card's accessible name and tooltip.

"Quick settings" at the foot of a card opens and closes it as an accordion (decided on 2026-12-23). An open card grows downward and lists the node's main settings, whose values are changed in place:

- a text box for text
- a combo box for a choice
- a stepper (− and ＋) with its value for a number
- a toggle for on and off

The card holds only the settings used most. Operating a control in the card does not open the detail panel.

The detail panel changes the same settings. Both write to the node's one setting by the same path, so a value changed in one shows in the other.

A card is 284px wide until the user resizes it, and only its width can be resized. The number of ports sets the height of a closed card. A change of state does not change its size.

Fit identifiers by measuring complete grapheme clusters at both ends. Keep the original name for assistive technology and tooltips. Wrap sentences where possible.

### Detail panel

Pressing a card outside its name, switch, ports, "Quick settings" and settings opens the detail panel. The panel lies over the graph and moves neither the graph nor its nodes. The rest of the graph stays usable while it is open.

It stands at the right, 398px wide, in a window of 960px or more. In a narrower window it stands at the bottom, and takes 52% of the graph's height or 460px, whichever is smaller. Escape closes it and keeps the selection. Its controls share one column at the right edge. Notices about safety and consent stay visible in it.

### Saving a workflow

An edited workflow has to be saved (decided on 2026-12-22). There are no drafts, and no recovery copies are made.

- Leaving an edited workflow brings up a question on the spot: save it, discard the changes or stay. This applies to switching to another workflow, leaving the graph and quitting the app. Staying keeps the edits as they were.
- In that question, each button that goes on names the step, such as **Save and switch**. The first focus is on **Keep editing**, and Escape does the same. A copy of the open workflow takes the edits either way, so its button says **Duplicate without saving**. Closing the window to the tray asks nothing, because the edits stay open.
- Only the node graph saves a workflow. The control panel chooses and starts one, and does not edit or save it. A button under the workflow it shows opens that one in the graph, which asks about unsaved edits first. Importing a preset always makes a new workflow.
- When a saved workflow changes elsewhere, it never replaces the one being edited without the user knowing. The edits stay, and the graph says that the file changed and offers a copy.

### Graph commands and the bottom bar

Keep the graph commands in groups on one line above the canvas when they fit. Use a tinted surface for selection, a lighter hover and a visible keyboard focus ring. A disabled command says why in its tooltip. Duplicate is in the menu of the open workflow, at the left end of the line, and in the right-click menu of a row (decided on 2026-12-23). Reserve no space on the line for speech controls.

The language preset of the whole workflow stands at the right end of the line above the canvas (decided on 2026-12-23), so that it stays readable at every zoom and beside an open detail panel. It is a value of the workflow, so show it as a field with its name and its value. Where room runs out, drop the name first, then the languages, and keep the number.

Commands that change only how the graph is seen stand in a group over the canvas, at its lower left: zoom in and out with the percentage between them, fit the whole graph, center the selected node, and a menu for the wheel and the flow animation (decided on 2026-12-23). Pressing the percentage returns to 100%. The group keeps its place at every UI size up to 200%.

The bottom bar holds what concerns the whole app:

- Stop all is a red square at the far right. Its scope is in its tooltip. It remains available over graph dialogs. The Models, Hotkeys, Resources and Settings dialogs omit both Stop all and Mute.
- ASTAROT's output mute sits next to Stop all. It can affect the virtual microphone, and its setting persists separately from workflows.
- Notifications open from a bell.
- The inputs and outputs in use are shown as icons alone, with their words in the tooltip and the accessible name (decided on 2026-12-23), so the user sees what is taken in and who can hear or read what goes out. Leave this area blank while nothing is live, and keep its status accessible to screen readers.

Keep the controls in place when routes or warnings appear. Keep confirmation, immediate failure feedback and time-limited undo at the point of action.

### Resources

Keep GPU measurements and limits on Resources. When the live caption preview cannot start, show the reason on the graph as well. Distinguish an unavailable measurement from a measured shortfall, and an estimate from a measurement. Shape and hatching tell them apart as well as color.

### Log

One list shows what went in and out in order of time, with the newest at the end. Each kind has an icon: mic input, typed messages, Listening, Chat reading, Talk AI's answers and notifications. The same icons above the list choose the kinds it shows. Talk AI's is there only while the feature is on or the list has an answer.

A row stays one line high. A result that arrives later fills the space kept for it and moves nothing. A result has a color and a sign only when it needs attention. Pressing a row opens the full text, the reason and the times below it.

The times of a message are a chart on one axis, like the network panel of a browser. Each output has one line with the way to it. A bar is as long as its step took, a dotted line is a wait, and a dot marks when the message was sent or began to play. An estimate is a dashed outline, because its number stands on it. The colors are those of the same work on Resources. The names and numbers are on the bars or beside them, so color is never the only sign. In a narrow window they go on a line above each bar. In a wide window each row has a small chart on an axis that all rows share. A narrower window drops the small charts and leaves their room to the texts.

The text the user reads stands out: the original of their own messages, and the translation of what others said. A narrow window keeps that text and drops the other. It shows the result as an icon.

The list follows new entries while its end is in view. It stays put while the user has scrolled back, has an entry open or is on a row with the keyboard. A dot on the button that goes to the latest entry then says that more have arrived.

### Settings menu

The settings menu is a column 256px wide beside the page, or 220px in a narrower window. Where both do not fit, a field beside the search shows the page that is open. It opens the menu over the page, and picking a page closes it (decided on 2026-12-23). Small windows scroll and drop no controls.

The menu groups its pages under four quiet headings (#554). The pages about the whole app come first (decided on 2026-12-22):

| Group | Pages |
|---|---|
| Ease of use | Appearance, Hotkeys |
| App | Updater, Resources, Advanced, Experimental, About |
| Conversation | Translation, Speech recognition, VRChat, Captions and VR, Talk AI, Saved phrases |
| Voice and reading | Device, Text to speech, Voice changer, Chat reading |

Talk AI and Saved phrases are in the menu while their experimental feature is on.

"Used for" stands between the pages about the whole app and the pages of the features, and shows where the app is used and for what. The place is one of three: VR, desktop or both. Any number of purposes can be picked, and the last one cannot be unpicked. The menu shows the pages those uses need. The choice turns no feature on or off.

Pages the uses leave out wait behind "More pages (n)" at the menu's foot. Showing them is not saved and changes no setting. The search finds a setting on a page the menu leaves out, opens the folds around it and moves the focus to it.

### Control panel, tray and Quick Chat

The control panel is for use during a conversation. Its state says "In use (n on)" while any of the six features is on, and "All off" when none is (#1503). Stop speech and Mute stand side by side at its top, then the active workflow with Stop all.

Quick settings holds three settings worth changing during a conversation: VRChat mute sync, the caption overlay and Always on top. Its button says how many are on.

A switch that misses something it needs says why when pressed, with a button to the page that provides it. A switch that is on can always be turned off. The panel names switches that are starting or stopping.

The panel lists each input and output format of the files it saves. While saving is on, the panel shows it. No control ends saving on its own: Stop all ends it with everything else (decided on 2026-12-23). The sharing controls show the JSON before export.

At its foot, Open settings brings the main window forward on Settings, Close panel leaves ASTAROT in the tray, and Quit ASTAROT ends the app (#1538). The tray menu starts with the same Stop speech and Mute (#1521).

Quick Chat is one surface to type on. The text has no frame, and the window grows with it. The line under the text shows how much of VRChat's 144 characters is used, and the part past them is tinted.

The window has no title bar. Dragging it anywhere outside the text and the buttons moves it, and the pointer turns into a hand there. A close icon stands at its top right.

Send is an icon that turns into a spinner while the message is on its way and a check mark once it is sent. Its tooltip says what Enter does. When VRChat or another output does not get the message, Quick Chat names it and says why.

After five seconds without an answer, Quick Chat offers to resume editing and warns about duplicate messages.

### Talk AI

Talk AI starts off. Its switch under Experimental says where voice and screen images go and how charges depend on the service plan. Turning it on adds its page and hotkeys, and each conversation still needs consent.

- Game and Stream each have a device picker, and both start on the system output. The review lists the service address and each use with its device.
- An output that others may hear needs an extra acknowledgement each time. That is a virtual microphone or any output the app cannot verify as local. On Windows the app can verify none.
- Changing a device, cancelling, leaving the page or starting a conversation resets the acknowledgement.

Screen sharing needs a connected service that accepts images, and answers that play only on verified local outputs, so it is unavailable on Windows. Its review shows the source, destination, interval and maximum image size each time. Cancel has focus and keeps the voice conversation open. Losing the source or stopping the sharing ends the conversation.

Proxy conversation has a switch of its own, and its settings appear only when both switches are on. A new version of its notice asks for all three confirmations again. Each start needs its own review of what the service receives, and consent to play answers into the virtual microphone. Opening the page starts neither speech recognition nor text to speech.

During a session a band above the page says in words what is sent and where the answer plays: the service, the microphone's sound, the screen and the virtual microphone. The band never shows what was heard or answered.

- The end button is there in every phase, also while connecting.
- When the main window is hidden or minimized, a small window offers the same controls at the top right of the work area, where the desktop allows placement.
- If the small window cannot show the controls, ASTAROT brings back the main window. If neither window can show them, it asks the core to end the conversation.

### Names of features

A feature is named by what it does, with its short technical name in brackets: Text to speech (TTS), Voice changer (RVC), Speech recognition (ASR), Chat reading (OCR). The control panel's switch, the settings page, the hotkey and the user guide use the same name.

Where the name does not fit on one line, it breaks before the bracket and never inside a word. The settings menu shows the name without the bracket. The bracket stays in the menu's tooltip and accessible name and in the page's own heading. A sentence that sends the user somewhere quotes the full name.

### Notices

Notices do not cover controls.

- In the control panel they appear at the top, under the stop controls.
- In the main window they appear in the bottom bar, one at a time on one line, with Undo where the action can be undone (decided on 2026-12-23). With too little room for one, it stands right over the bar with all its words.

The same notice is not stacked. A failure that lasts stays until it is closed or over.

Keep the notification history in memory. Record a failure before a recovery replaces its notice. Show the age of each entry and allow filtering. The history overlays the graph and leaves Stop all available.

### Tooltips

A tooltip opens while the pointer is on its control and while the control has keyboard focus. A press or Escape puts it away. It moves to another side when it does not fit and stays inside the window.

A tooltip does not repeat words in sight on its control. Its words are also in the control's accessible name or description.

## Roles in settings

Cap the body at 800 logical pixels at 100% and scale the cap with the text. Use spacing between groups. Hover and keyboard focus cover the whole row through the switch. Keep consent, failure reasons and instructions about restarts and keys visible.

Settings pages use five roles, and each must be recognizable without reading it.

| Role | Look at 100% | Use |
|---|---|---|
| Page name | 18px / 600, text color, at the top of the page | The page |
| Group title | 15px / 600, secondary text, above the group's ground | A group of settings |
| Item label | 14px / 500, text color, wraps | The name of one setting |
| General description | 12px / 400, description text; a hint after the label (see "Principles") | What a setting does, true on every PC |
| Environment readout | 13px / 500, surface background, 1px hairline border (no left bar), 8px radius | What this PC and this session report now: GPU and memory, server state, download progress, model support |

A group's rows share one rounded ground with no frame and no lines between them. Frames are kept for real units, such as one model.

A readout states its condition in words. Its color repeats the words (active in the accent color, warning amber, failed red) and never replaces them. Do not use thick left-edge colored bars on readouts, status cards or callouts; distinguish states with words, icons and subtle surface borders.

### Patterns beyond settings

Screens outside Settings extend the same rules where narrow widths, consent text, time-limited actions or VR interaction apply (decided on 2027-01-02; real screens and the maintainer's latest decisions remain authoritative over this document):

- **Narrow drawers (Type 7)**: When the label column is narrower than 200px (such as the 398px node detail drawer), move inline explanations into an info tooltip beside the label, state the source at the section heading with a per-row override pill only where changed, and place units inside numeric field suffixes.
- **Consent dialogs (Type 8)**: Structure long consent dialogs in three layers: (1) a compact facts grid (size, license, host or memory estimate), (2) always-visible required terms, prohibitions, credit conditions and memory limits formatted with role-boundary line breaks inside a bordered surface card, and (3) technical details (benchmarks, converters, URLs, file hashes) inside the `Breakdown` fold.
- **Immediate-action and VR surfaces (Type 9)**: Do not hide delivery failures behind a hover tooltip on compact or timed surfaces. Show the destination and short reason directly on one line (details in a tooltip where available). Place time-limited inline confirmation popovers above their button so they do not cover neighboring panels. On VR overlays, avoid relying on info tooltips; keep status text to a short single line or compact badge.
- **Empty states and flow selectors (Type 10)**: An empty state shows a one-line heading, primary action buttons and at most one non-redundant hint line. Workflow template selectors show port-colored mini-node chains rather than truncated prose paths.
- **Status badges and pills**: Keep badges, pills and heading-side status labels concise (up to 8–10 characters) and non-wrapping; place any fuller explanation in an adjacent info tooltip or a quiet single-line note underneath.

### Order of a page

A page opens on what a first start needs (#554). What the page needs first is in sight without opening anything. What is set once to taste comes last, behind the "More settings" fold.

A setting has one place. Another page that touches it has a row whose button names that page. The button quotes the page's name as the menu has it and says what is done there, such as "Change the destination on the Advanced page" (#537). A button that only names the action reads as if it acted in place.

### Saving

Every setting saves by itself; there is no save button and no "saved" notice (#1111).

- A text field saves on Enter or when focus leaves it, once its check accepts the value. Escape puts the saved value back.
- An API key is saved only on Enter, for the destination shown. Leaving the field or page never sends it and drops what was typed. To remove a saved key, use the delete button and confirm.
- A slider saves when it is let go, and at once when moved by the keyboard. A choice or a switch saves at once.
- Fields that only work together save together, such as the TLS certificate and key or the parts of a message format.
- An empty field says what empty means there, in its placeholder: the default in force, "not set", or the range or shape of the value. A sample starts with "e.g." so that it does not read as the value in use. A field for a key never shows a sample that looks like one.
- A value a field refuses is never sent. Words under the field say what is wrong. A refusal by the core is written there too.
- A field stays usable while a save waits. An edit made meanwhile is saved once that save ends.
- When a save gets no answer within 5 seconds, the text under the field says so. The field can be edited and saved again (#1332).
- Leaving a page with a refused value drops it, and nothing asks first.

Opening a page never saves anything, and saving one field never switches what a feature does. A choice like "use RVC for direct voice" is its own button (#436).

While a page that sets keys (Hotkeys or Saved phrases) has focus, the hotkeys are paused, so a key pressed there does nothing else. They work again as saved when another page or window takes over.

Translation, Speech recognition and Talk AI show the Enter shortcut beside the API keys. Their page headings explain automatic saving in a tooltip. On the other pages, the page heading's tooltip says that changes apply at once.

While a change waits for the app to start again, the page says so in the warning color. The setting changed carries the warning badge "Restart needed" with a plain "Restart now" button under it (#1533). Nothing restarts by itself.

### Mute and stop

Mute has one name everywhere, and the name says what stops: "Mute ASTAROT's audio output" (decided on 2026-12-01). It silences ASTAROT's own audio output, Talk AI's voice in the virtual microphone included. Recognition, translation and text delivery go on, and the microphone is not stopped.

The name is the settings row's label, the tray menu's item and the button's accessible name. Where it does not fit, the button shows "Mute", or "Muted" while muted. Mute is a toggle that stays pressed, amber while pressed. What it silences on the route in use is in its tooltip.

Stop has one name too: "Stop speech" (#476). It stops what is being read aloud and clears the queue. It changes neither text to speech's switch nor mute.

- In settings it is in the top bar while there is something to stop. Its room stays when it is gone, so Mute does not move.
- In the control panel it keeps its place and is drawn at half strength while there is nothing to stop. Its words answer a press: "Stopping…", then "Stopped".
- The node graph has no "Stop speech". It has "Stop all" in the bottom bar.

"Stop all" asks before it stops anything, because it also ends the recordings to files (decided on 2026-12-23). The question lists what would stop. Everything keeps running until the user confirms it, and Escape takes it back. The bottom bar then says the result.

Talk AI's voice is stopped on its own band, not by "Stop speech" (decided on 2026-11-29). The band has "End conversation", "Stop the answer" and, for a service that waits for the user to finish, "Done speaking". A proxy conversation has "Stop the answer", "Resume" and "End proxy conversation".

## Elevation & Depth

Group controls with spacing, alignment and quiet surfaces. A dim backdrop identifies modal scope. Avoid decorative elevation in routine forms. A dialog has an edge and no shadow. One dialog is seen at a time.

## Shapes

Controls have gently curved edges. Corners take the `rounded` steps (2, 4, 8 and 12px). The other radii are a bar's or a track's round end (half its height) and the preview of a chat bubble. Preserve user window-corner preferences.

## Components

The parts of the screens come from `segal-cpui` on crates.io. Use a part it has before writing one. Copy code from another project only after its license is checked and recorded (`docs/internals/licensing.md`).

### Controls

One control per job (#436):

- A setting is turned on or off with a switch. A checkbox confirms consent or picks several from a list.
- The control of a setting row sits at the row's right end, and all of them end on one vertical line. A row stacks in a window narrower than 700px, or where the label and the control do not fit side by side. In a stacked row the control goes under its label.
- A button and a field are 40px tall. The compact ones are 32px.
- A choice from a list looks like a field. A value longer than its field is shortened inside it, and the tooltip shows all of it.
- A path field has a button beside it that opens the system's picker, "Choose file" or "Choose folder" (#1231). The field stays the way to type or paste a path.

### Buttons

- The button filled with the accent color is the step a dialog or form exists for, such as start or consent. Other actions are outlined or plain.
- A button that stops or removes something has red words and no fill. It is drawn at half strength while there is nothing to stop, and keeps its place, its focus and its tooltip.
- Stop all in the bottom bar is a red square with no fill behind it. The ground of the other buttons appears under the pointer.
- A button that opens a review before a download is "Review download" and is not filled, since nothing downloads until the review's own button is pressed.
- The graph's commands are icons with no frame. The name is in the tooltip and the accessible name.

### Room for what changes

Pressing a control, or an answer arriving, moves nothing around it (#912). A row in a list keeps its height and place when its state changes. A button that comes and goes keeps its room.

### Model catalogs

A catalog lays out its models as cards, or as a list. Each shows the name, the license and size, its warnings, its state and its progress, in the same order. A card has one main action, and its accessible name includes the model's name.

A model on the PC is used from its card. A model not on the PC opens its download review. The review shows the size, the license, its restrictions and the connection before consent, and nothing downloads before that.

The option the app recommends keeps its name and adds "(recommended)", with the reason under it (#1514). The reason is a guide, since how well a model runs depends on the PC.

### Confirmations

Ask before these actions:

- clearing a conversation
- cancelling a model download
- removing a saved key
- quitting during work

Focus starts on the safe action, and Escape cancels. The question names what will be lost. The label that resets the captions names both layouts.

### Start-up and setup

There is no splash screen. While the core starts, the control panel shows the step it has reached, and the controls under it keep their places. A failed start is a dialog with the reason, the next step, a retry and a quit action.

The setup guide shows what each step still needs and offers a way back from the page it opens. It downloads nothing and starts no feature by itself.

Each question and each step of the guide has a box of its own, with its number and name at the head. The numbers count what is shown. The state of a step is at the right edge, so that the states stand under each other. Inside a box, what was found is a plain line and what needs attention is a readout. The progress is a line above the boxes, because a box is a step.

### Words

- English headings, labels and options use sentence case. Only names and acronyms keep their capitals (VRChat, OBS Browser Source, API key).
- Text addressed to the user speaks of "your PC", or leaves the PC out where it adds nothing; never "this PC" (#437). <!-- writing-exempt: quotes the form the rule rules out -->
- A value the engine uses internally is shown in the screen's words ("CPU", "Automatic"), never as its raw id.
- Say what was tested in the user's words, such as which GPU was used and what is not checked yet. Do not write it as a test record (#472).
- Japanese text puts no space between Japanese and a Latin word or name, and translates an English word unless it is a name (#476). The [Japanese guideline](docs/writing/japanese-guideline.md) has the rest.

### Motion

Motion uses `SegalMotion` in `segal_cpui::tokens`: `fast` is 0.12 seconds and `normal` is 0.20 seconds. It shows where something comes from, that an action worked, or where to act next. It is not used as decoration.

A pressed control changes color at once. An action that waits on the core shows its pending state as soon as it is pressed and ignores repeat presses until it settles. With reduced motion (`reduced`) nothing moves, and what motion told is told without it. The flow drawn along the graph's wires stops too.

## The user guide (site/)

The guide is a reading surface in the same Dark Studio direction (chosen on 2026-11-15). The app's look is kept to the frame, and the reading column stays calm: about 40 Japanese characters a line, the reader's own fonts (no web font), real contrast.

### Palette

- The guide uses the app's Graphite theme and a light variant. `tools/site_tokens.mjs` writes both sets of color tokens to `site/theme/tokens.css`. The Pages workflow checks that file, the hue and chroma rule and the contrast. The guide's parts use only those role tokens. The reader's OS picks the scheme, and the top bar has a switch.
- Rspress draws its brand color as text (the page you are on, a hover, a search match), so it takes `state-active`, an accent that reads as text in both schemes. The button fill is `primary`.

### Parts of a page

- The signature is the route strip at the top of each voice and text feature page and each audio-route page: the steps voice or text passes through, with an accent border around this page's step. The lanes are not colored by direction. The lane's name says whether it carries what you send or what comes back. A page names its route in front matter (`route: tts`); the routes are in `site/theme/lib/routes.ts`.
- A section heading is the title with a hairline running to the right and no rule above.
- Callouts, "what you need" lines (`<Needs>`) and folds sit on the raised surface with a hairline all round. State color is in the title and a tint of the border, amber for warnings and red for danger, with no thick side stripe.
- A short list of features is `<FeatureRows>`: the name, which is the link, in its own column and one line of what it does.

### Home page

- The product name on the home page is solid text at the largest size. Buttons use the control radius (8px), not pills.
- Under it, each feature sits beside a short loop of its route (`showcase` in the home page's front matter). The loops are rendered with Remotion from `site/motion` into `site/public/motion/<lang>/`: one worked example per feature, the diagram growing one part at a time as the signal reaches it, held long enough to read, then leaving so the loop starts empty. The page shows the finished scene as a still until the reader presses Play. The text beside a loop carries the meaning, and the loop says nothing the text does not.

## Do's and Don'ts

- Do preserve model consent, independent switches and stop/mute behavior.
- Do check Japanese labels, long paths, keyboard navigation and narrow windows using production components.
- Do retain the distinction between configured, pending, active and failed states.
- Do not add a secondary label or an always-visible explanation where the layout can carry the meaning. A longer explanation goes in a tooltip.
- Do not introduce remote fonts, or a UI framework other than CPUI (ADR-021).
- Do not imply connection, model readiness or microphone activity through decorative indicators.

---

# ASTAROTのデザイン（日本語版）

> 正しいのは実物のコードと保守担当者の最新の決定です。この文書はそれに合わせます（2026-12-22の決定）。画面と文章が食い違うときは両方を確かめてから文章を直します。日付の付いた決定は、その実装が入るまでコードより先に書かれていることがあります。対象は`native/app`と`native/ui`にあるCPUIの画面と、crates.ioの部品キット`segal-cpui`です。0.8.xの画面は[保存されたソース](https://github.com/kein5/astarot/tree/24c0f2a1a577655115b1660f3467e58bf420b2f9)にあります。

## デザインの方向

**会話と音声の操作を優先**

見た目の演出より会話と音声の操作を優先します。使い慣れた設定とウィンドウの操作は保ちます。

保守担当者は2026-10-30に作り直しを決め、2026-11-18に濃い紫とライラックの配色を選びました。2026-12-23から既定のテーマはGraphiteです。以前のテーマ「Lilac」を保存していた場合は「Indigo」が選ばれます。

0.9.0からはデスクトップもVRもCPUI版だけを配布しています（ADR-021）。

**どの画面でも守ること。** 画面を作るときは方針、色、役割、名前、設定の保存の仕方を守ります（ADR-021の2の決定3）。

- 「原則」と「することとしないこと」にある方針
- 「色」にある配色とコントラストの決まり
- 「設定画面の役割」にある役割
- 機能、停止、ミュートがそれぞれ持つ1つだけの名前
- どの設定も自分で保存されるという決まり

**主な特徴:**

- メインウィンドウにはノードグラフを広げます。サイドバーとのあいだは濃い地の色で分けます。
- テーマのアクセントの色は主な操作、選択中の項目、キーボードのフォーカスを示します。
- TTS、RVC、モデルの取得は同じ行と操作部品で作り、1つのアプリとして感じられるようにします。

## 原則

**説明するのは文字ではなく配置です（#614）。** 画面の部分が何か、何に属するか、どんな状態かは置き場と形、大きさ、色、動きで示します。補助のラベルや説明の行を足すのは、配置では意味を伝えられないときだけです。

長い説明はツールチップに入れます。ツールチップはポインターを載せたときとキーボードでフォーカスしたときに開きます。その言葉は操作部品の読み上げの名前か説明にも残します。

意味を持つ言葉は消しません。操作部品には名前があり、読み出しは状態を言葉で伝えます。

同意の文は見える場所に置きます。色だけで何かを伝えることはしません。

### ヒント

設定の一般的な説明はヒントにします。項目名のあとに小さな情報の印を置き、説明はツールチップに入れます。

ツールチップは項目名にポインターを載せているあいだと、行の操作部品にキーボードのフォーカスがあるあいだに開きます。見出しの印は印そのものがフォーカスを受けます。操作部品が項目名の下に来る配置では、操作部品を覆わないように項目名の上に開きます。

説明の言葉は操作部品の読み上げの説明として残します。

### 画面に残すもの

操作の前に読む必要があるものはツールチップだけに入れません。

- 取得の前の同意とライセンスの文、声のクレジットの条件
- 警告、失敗の理由、無効な操作が何を待っているか
- 使っている値とこのセッションの状態（読み出しで示します）
- PCの外へ出るものと、スイッチを切り替えたときにその機能のほかに変わるもの

最後の項目は項目名の下に1文で書きます。詳しい内容はその文のあとのヒントに入れ、読み上げの説明も1文、詳細の順にします。利用状況の送信、文や音声を送る相手のサービス、実験的機能はこの形で書きます。

行にはその行が扱うものの名前を付けます。ボタンを押すと何が起きるかはボタンの名前とツールチップで伝えます。ある機能を使う人だけに要る注記は、その機能がオンのあいだだけ示します。

## 色

既定のテーマはGraphiteで、ベースの色`#1F1F22`とアクセントの色`#9AA8F0`から作ります。Lilac以外のテーマはどれもLilacの配色から導きます。そのため、この章ではLilacの配色を説明し、色の名前もLilacでのものを使います。

Lilacの配色はASTAROTのブランドの3色（`docs/brand/astarot/`）から作ります。Dark Plum `#261633`、Lilac `#A47AF5`、Off-White `#FAFAFC`です。役割に合う色がブランドにあれば、そのまま使います。

なければDark PlumかLilacの明るさだけを変えて作ります。OKLCHの色相は元の色から3°以内に収め（Dark Plumは308°、Lilacは297°）、彩度は元の色を超えません。そのため、作った色が別の色相に寄ることも元の色より鮮やかになることもありません。

| トークン | ブランドの色との関係 |
|---|---|
| `canvas` | Dark Plum |
| `rail` | Dark Plumを暗くした色 |
| `surface`、`border`、`field-border` | Dark Plumを明るくした色 |
| `primary`、`readout-rule` | Lilac |
| `primary-hover`、`state-active`、`focus` | Lilacを明るくした色 |
| `text` | Off-White |
| `secondary-text` | ブランドボードで色見本を囲む灰色 |
| `description-text` | 暗い横長ロゴの副題の色 |
| `state-warning`、`state-failed` | なし（「固有の意味を持つ色」を参照） |
| `speaker-a`〜`speaker-d` | なし（「固有の意味を持つ色」を参照） |

### 段とテーマ

アプリの色は10段の目盛り2本から取ります。1本はテーマのアクセントの色から、もう1本はベースの色から作り、どの役割も1つの段を使います。テーマ「Lilac」では、この2色がLilacとDark Plumです。

Graphiteを含むほかのダークプリセットと利用者が決めた2色では、Lilacの段をもとに段を作ります。それぞれの段の明るさを保ち、色相を新しい色に合わせます。

段と役割と試験の一覧は[CPUI版Segalのテーマ](docs/design/components/segal-theme.md)にあります。既定は Graphite です。「デザイン」にはダークとライトのテーマを6種類ずつ並べ、選択中のテーマにチェックマークを付けます。一覧の下でカスタム配色を選べます。Diurnal は `diurnal` として保存します。設定を読み込むときに旧 ID の `paper` を `diurnal` に移行します。

front matterの値はテーマ「Lilac」のもので、利用者向けマニュアルの配色も同じ値です。アプリで違うのは1つだけで、ポインターを載せた主なボタンの塗りは`state-active`（`#b797f8`）です。`primary-hover`は利用者向けマニュアルがここから読みます。

グラフの地には中立色の端の段、設定の地には`canvas`、移動のための列には濃い`rail`、欄と群には持ち上げた`surface`を使います。重いカードは作りません。オンかどうかはラベルとスイッチの位置でも示します。

### 固有の意味を持つ色

ブランドには警告とエラーの色がありません。警告は琥珀色、失敗は赤のままにします。紫にすると稼働中の状態に見えるためです。

明るさは稼働中のライラックに合わせ（OKLCHで0.74）、彩度は低くします（0.10）。3つの状態の重さがそろい、その中でLilacがいちばん鮮やかに見えます。

話者の4色はどのテーマでも色相を変えません（#1036）。声の出た順に紫、琥珀色、緑、ばら色です。誰が話したかは必ず言葉でも示すので、色だけで声を見分けることにはなりません。

リソースのページは機能の色にもこの4色を使います。

ノードグラフにはポートを通るものを示す固定の色があります。音声は青緑、テキストは紫です。動作中のノードは緑で示します。

塗りのない赤い文字は何かを止める操作や取り除く操作を示します。

### コントラスト

コントラストはWCAG 2.xで、`canvas`と`surface`と`rail`の上で測ります。本文、副次の文字、説明の文字、状態の3色、話者の4色は4.5:1以上です。Lilacは`surface`の上で4.5:1に届きます。

Lilacの塗りの上の文字はDark Plumです（5.4:1）。白では3.1:1しかありません。フォーカスの輪は3:1に届きます。

欄の枠（`field-border`）は、スイッチの溝や輪郭だけのボタンにとっても唯一の縁です。欄の塗りである`surface`に対して3.5:1、欄を置くほかの地に対して3:1に届きます。

ブランドボードのラベルの灰色（`#777082`）は`surface`の上で3.04:1しかないので、欄の枠はDark Plumを明るくして作ります。領域を分ける細い線（`border`）は3:1を下回っても構いません。

この数値に届かない色は色相を保ったまま明るさで直します。

## 文字

利用者が設定したUIフォントとUIの大きさを保ちます。起動時に画面の言語に合う推奨書体をOSから探します。なければ検証済みの取得ファイル、OSの標準フォントの順に使います。フォントの取得は「デザイン」の確認画面で利用者が同意して開始したときに限ります。

アプリの文字はfront matterの`typography`にある8つの大きさを使います（#568）。100%で12、13、14、15、16、18、20、24pxです。

UIの大きさに合わせて40%から200%まで変わります。あいだの大きさは足さず、いちばん近い段にします。VRの中のページも同じ大きさを使います。

文字で示すパスとパスの欄は等幅の書体にします。日本語の書体では`\`が円記号に見えることがあり、それを防ぐためです（#1535）。パスの全体はツールチップに出します。

## レイアウト

### メインウィンドウ

メインウィンドウは最初にノードグラフを出します。設定は同じウィンドウで開き、リソースもそのページの1つです。

グラフへはワークフローの一覧の行から戻ります。そのため、設定にはグラフへ戻るボタンを置きません（2026-12-23の決定）。下部バーはどちらの画面にも残ります。

グラフの操作と動きは、別の決定がないかぎりComfyUIに合わせます（2026-12-22の決定）。

メインウィンドウにメッセージの入力欄は置きません。文字で送るときはQuick Chatかコントロールパネルを使います。

サイドバーとグラフのあいだは余白と濃い地の色で分けます。輪郭線は操作の状態を示すときだけ使います。

### サイドバー

サイドバーの開閉ボタンは見出しの上の左端に置きます。開いても畳んでも同じアイコンを使い、押せる範囲を動かしません。ワークフローの行を押すとグラフが開きます。「ログ」は下部の区切り線のすぐ上に置きます。下部にはSegalの区切り線を1本引き、その下に「モデル」「ホットキー」「リソース」「設定」を並べます。いずれも現在の画面の上にダイアログを開きます。「モデル」では「リソース」のリンク先と同じモデルカタログを開きます。「ホットキー」では割り当てを確認できます。変更は「設定」の「ホットキー」で行います。

ワークフローの行は1段で、高さは100%で52pxです。状態の印と名前とスイッチを並べます。

状態が変わっても行と印とスイッチの大きさと位置は変えません。グリップと位置は並び替え中だけ示します。

| 状態 | 印 |
|---|---|
| オフ、または止まっていて直すものがない | 淡い輪 |
| オンで、動いているものがないワークフロー | 橙の輪 |
| 動き始めるところ | 回る弧 |
| 動いている | 点の入った緑の輪 |
| 直せる理由で止まっている | 「!」の入った橙の輪 |
| 始められなかった、または状態が分からない | 「×」の入った赤い輪 |

一覧の行、ノードカード、ノードの詳細、キャンバスの上の名前は同じ印を使います（2026-12-23の決定）。形で状態を伝え、色はそれを重ねて示します。橙は警告の色、赤は失敗の色で、収音中を示す印は置きません。状態の言葉、問題の理由、処理中の知らせ、ノード数はツールチップと読み上げ名に残します。

ワークフローのスイッチはどの倍率でも同じ行に置きます。選択、ホバー、フォーカス、押下の地はスイッチまで広げます。

### ノードカード

カードを開かなくても、選んでいるものと動いているかどうかと止まっている理由が分かるようにします。

カードの形はどの種類のノードでも同じです。アイコンと名前とスイッチの見出し、状態の1行、ポートの順に並べます。種類によって変わるのは状態の言葉とポート、開いたときに並ぶ設定だけです。

状態の印は[サイドバーの印](#サイドバー)と同じです。接続や準備の不足と同意待ちには「!」の印を使い、理由を状態の行に書きます。状態の全文は読み上げ名とツールチップに残します。

カードの下端の「簡易設定」で、カードをアコーディオンとして開け閉めします（2026-12-23の決定）。開いたカードは下へ伸び、そのノードの主な設定を並べます。値はその場で変えられます。

- 文字はテキストボックス
- 選択肢はコンボボックス
- 数値はステッパー（−と＋）と値の欄
- オンとオフはトグル

カードに載せるのはよく使う設定だけです。カードの中の欄を操作しても詳細パネルは開きません。

同じ設定は詳細パネルでも変えられます。どちらもノードの1つの設定へ同じ手続きで書き込むので、片方で変えた値はもう片方にも出ます。

カードの幅は利用者が変えるまで284pxで、変えられるのは幅だけです。閉じたカードの高さはポートの数で決まります。状態が変わっても大きさは変えません。

識別子の省略は書記素のまとまりごとに両端の幅を測って決めます。元の名前は読み上げとツールチップに残します。文は折り返せる場所では省略しません。

### 詳細パネル

カードの名前、スイッチ、ポート、「簡易設定」、設定の欄のほかを押すと詳細パネルが開きます。パネルはグラフに重ねるだけで、グラフもノードも動かしません。開いているあいだもグラフの残りの部分は操作できます。

幅が960px以上のウィンドウでは右に398pxの幅で出します。それより狭いウィンドウでは下に出し、高さはグラフの52%と460pxの小さいほうにします。Escapeで閉じても選択は残ります。

操作部品は右端の1列にそろえます。安全と同意の注意書きはパネルの中で常に見せます。

### ワークフローの保存

編集したワークフローは保存する必要があります（2026-12-22の決定）。下書きは持たず、復元用のコピーも作りません。

- 編集したワークフローから離れるときは、保存と破棄と留まることのどれにするかをその場で尋ねます。別のワークフローへの切り替え、グラフから離れるとき、アプリの終了が対象です。留まれば編集はそのまま残ります。
- この確認では、先へ進むボタンに「保存して切り替える」のように続く操作を書きます。最初のフォーカスは「編集に戻る」に置き、Escapeでも同じく戻ります。開いているワークフローの複製にはどちらを選んでも編集が入るので、ボタンは「保存せずに複製」とします。ウィンドウを閉じてトレイに残すときは編集も開いたままなので、何も尋ねません。
- 保存できるのはノードグラフだけです。コントロールパネルはワークフローを選んで開始しますが、編集と保存はしません。表示中のワークフローの下のボタンでそれをグラフに開けます。未保存の編集があれば、グラフが先に確認します。プリセットを取り込むと必ず新しいワークフローになります。
- 保存済みのワークフローがほかの場所で変わっても、編集中の内容を利用者が知らないうちに入れ替えません。編集は残し、ファイルが変わったことを示して複製を案内します。

### グラフの操作と下部バー

グラフの操作は群に分け、収まるときはキャンバスの上の1行に並べます。複製は行の左端にある、開いているワークフローのメニューと、一覧の行の右クリックメニューに置きます（2026-12-23の決定）。読み上げの操作のための場所は空けません。

選択中の地には色を付け、ホバーでは明るくし、キーボードのフォーカスには輪を出します。使えない操作の理由はツールチップに書きます。

ワークフロー全体の言語プリセットはキャンバスの上の行の右端に置きます（2026-12-23の決定）。グラフの倍率を変えても、詳細パネルを開いても読めるようにするためです。ワークフローの値なので、名前と値のある欄にします。場所が足りないときは名前、言語の順に省き、番号は残します。

グラフの見え方だけを変える操作は、キャンバスの左下に重ねて並べます（2026-12-23の決定）。縮小と拡大、そのあいだの倍率、全体表示、選んだノードを中央に出す操作、ホイールの働きと流れの動きを選ぶメニューを置きます。倍率を押すと100%に戻ります。UIの大きさを200%にしても置き場は変えません。

下部バーにはアプリ全体に関わるものを置きます。

- 「すべて停止」は右端の赤い四角です。止まる範囲はツールチップに書きます。グラフのダイアログを開いていても押せます。「モデル」「ホットキー」「リソース」「設定」のダイアログには「すべて停止」とミュートを置きません。
- ASTAROTの音声出力のミュートは「すべて停止」の隣に置きます。仮想マイクにも影響することがあり、設定はワークフローとは別に保存します。
- 通知はベルのアイコンから開きます。
- 使っている入力と出力はアイコンだけで示し、言葉はツールチップと読み上げ名に入れます（2026-12-23の決定）。何を取り込んでいるか、誰に聞こえるか、誰が読めるかが分かるようにします。何も動いていないときは空白にし、状態は読み上げで分かるようにします。

経路や警告が出ても操作部品の位置は変えません。確認、すぐに出す失敗の知らせ、時間を限った取り消しは操作した場所に出します。

### リソース

GPUの計測値と上限はリソースのページに置きます。字幕のプレビューを始められないときは、その理由をグラフにも出します。

測れなかったことと、測って足りなかったことを区別します。見込みと実測も区別し、色に加えて形と斜線でも見分けられるようにします。

### ログ

入力と出力の記録を1つの一覧に時刻順で並べ、いちばん新しいものを末尾に置きます。マイク、手入力、聞き取り、チャット読み取り、おしゃべりAIの応答、通知にはそれぞれアイコンがあります。一覧の上に同じアイコンのボタンを並べ、出す種類を選べるようにします。おしゃべりAIのボタンは、機能がオンのときか、一覧に応答があるときだけ出します。

行の高さは1行分のまま変えません。結果はあとから届いても、空けておいた場所に入るので何も動きません。結果に色と印を付けるのは、利用者に見てほしいときだけです。行を押すと、全文、理由、時間がその下に開きます。

メッセージの時間は、ブラウザーのネットワークの画面のように、1本の時間軸の図で示します。出力ごとに1行を使い、そこに届くまでの流れを並べます。帯の長さは段階にかかった時間、点線は待ち時間、丸の位置は送信した時点か再生を始めた時点です。目安の値は、上に数値を載せるので斜線ではなく破線の枠で描きます。色は、リソース画面で同じ処理に使う色とそろえます。名前と数値を帯の上か横に置き、色だけでは区別させません。狭いウィンドウでは、名前と数値を帯の上の行に移します。広いウィンドウでは、全部の行に共通の時間軸で、各行に小さな図を出します。狭いウィンドウでは小さな図を省き、その分を文に回します。

利用者が読む文を目立たせます。自分のメッセージは原文、相手の発言は訳文です。狭いウィンドウではその文だけを残し、結果はアイコンで示します。

末尾が見えているあいだは、一覧が新しい記録に付いていきます。さかのぼって読んでいるとき、行を開いているとき、キーボードで行を選んでいるときは動かしません。そのあいだに届いた記録は、最新の記録へ移るボタンに点を付けて知らせます。

### 設定のメニュー

設定のメニューはページの横の列です。幅は256pxで、狭めのウィンドウでは220pxにします。小さいウィンドウではスクロールさせ、操作部品を省きません。

両方が並ばないウィンドウでは、開いているページの名前を検索の横の欄に示します。欄を押すとメニューがページの上に重なって開き、ページを選ぶと閉じます（2026-12-23の決定）。

ページは控えめな見出しの4つの群に分けます（#554）。アプリ全体に関わるページを先に並べます（2026-12-22の決定）。

| 群 | ページ |
|---|---|
| 使い心地 | デザイン、ホットキー |
| アプリ | アップデート、リソース、高度な設定、実験的機能、ASTAROTについて |
| 会話の基本 | 翻訳、音声認識、VRChat、字幕とVR、おしゃべりAI、定型文 |
| 声と読み取り | デバイス、テキスト読み上げ、ボイスチェンジャー、チャット読み取り |

おしゃべりAIと定型文は、その実験的機能がオンのあいだだけメニューに出ます。

「用途」はアプリ全体のページと機能のページのあいだに置き、使う場所と何に使うかを示します。使う場所は「VR」「デスクトップ」「VRとデスクトップ」のどれか1つです。何に使うかはいくつでも選べ、最後の1つは外せません。

メニューにはその用途に要るページを出します。用途を選んでも機能のオンとオフは変わりません。

用途に入らないページはメニューの下の「ほかのページ（n）」に入れます。これを開いたことは保存せず、設定も変わりません。検索はメニューに出ていないページの設定も見つけ、まわりの折りたたみを開いてその設定へフォーカスを移します。

### コントロールパネル、トレイ、Quick Chat

コントロールパネルは会話の最中に使います。6つの機能のどれかがオンなら「使用中（n個オン）」、どれもオンでなければ「すべてオフ」と示します（#1503）。上に「読み上げを停止」と「ミュート」を並べ、その下に適用中のワークフローと「すべて停止」を置きます。

会話の途中で変えることの多い3つの設定は「クイック設定」にまとめます。VRChatとのミュート同期、字幕の重ね表示、最前面固定です。ボタンにはオンの数を示します。

準備が足りないスイッチを押すと、その理由と、用意できるページを開くボタンを出します。オンのスイッチはいつでもオフにできます。開始中と停止中のスイッチには機能の名前も示します。

ファイルへの出力は入力と形式ごとに並べます。保存しているあいだはパネルにそのことを示します。保存だけを終える操作はなく、「すべて停止」がほかのものと一緒に終えます（2026-12-23の決定）。ワークフローを共有する操作では書き出す前にJSONを見せます。

いちばん下の「設定を開く」はメインウィンドウの設定を前に出します。「パネルを閉じる」ではASTAROTがトレイに残り、「ASTAROTを終了」でアプリを終えます（#1538）。トレイのメニューも先頭に「読み上げを停止」とミュートを置きます（#1521）。

Quick Chatは、窓全体が1つの入力面です。文を枠で囲わず、文が増えると窓が伸びます。文の下の線は、VRChatに表示される144文字のうちどこまで使ったかを示し、超えた部分には色を付けます。

窓にタイトルバーはありません。文とボタンのほかの場所をドラッグすると窓が動き、そこではポインターが手の形になります。右上に閉じるアイコンを置きます。

送信ボタンはアイコンだけです。送っている間はスピナーに、送り終えるとチェックに変わります。ツールチップはEnterの働きを示します。VRChatなどの出力先にメッセージが届かなかったときは、出力先と理由を表示します。

Quick Chatは5秒たっても応答がなければ、編集に戻れることを示し、同じメッセージが重なる場合があると知らせます。

### おしゃべりAI

おしゃべりAIは最初はオフです。オンにするとページとホットキーが加わり、対話を始めるたびに同意が要ります。「実験的機能」のスイッチには音声と画面の画像をどこへ送るかと、料金がサービスの契約で変わることを書きます。

- 「ゲーム」と「配信」はそれぞれ出力先を選べます。どちらも最初はシステムの出力です。確認の画面には接続先と、用途ごとの出力先を並べます。
- ほかの人に聞こえるかもしれない出力には、毎回もう1つの確認が要ります。仮想マイクと、手元だけで鳴ると確かめられない出力が対象です。Windowsではどの出力も確かめられません。
- 出力先を変えたとき、取り消したとき、ページを離れたとき、対話を始めたときは、この確認を最初に戻します。

画面を見せられるのは、画像を受け取れるサービスにつながっていて、応答がすべて手元だけで鳴ると確かめられたときです。そのためWindowsでは使えません。

確認の画面には毎回、見せる画面、送り先、間隔、画像の最大の大きさを示します。最初のフォーカスは「キャンセル」に置き、取り消しても声の対話は続きます。見せる画面がなくなったときと共有を止めたときは対話を終えます。

代理会話には別のスイッチがあり、設定は両方のスイッチがオンのときだけ出ます。注意書きを改めたときは3つの確認をもう一度求めます。

始めるたびに、サービスへ渡すものの確認と、答えを仮想マイクへ流すことへの同意が要ります。ページを開いても音声認識と読み上げは始まりません。

対話のあいだはページの上の帯に、何を送っていて応答がどこで鳴るかを言葉で示します。サービス、マイクの音声、画面、仮想マイクです。聞いた内容と答えた内容は帯に出しません。

- 終了のボタンは接続中も含めていつでも押せます。
- メインウィンドウを隠すか最小化したときは、作業領域の右上に小さいウィンドウを出して同じ操作を置きます。デスクトップが置き場を選べる場合に限ります。
- 小さいウィンドウに操作を出せなければメインウィンドウを前に戻します。どちらにも出せなければ中核に対話の終了を求めます。

### 機能の名前

機能の名前は何をするかで付け、短い技術名を括弧に入れます。「テキスト読み上げ（TTS）」「ボイスチェンジャー（RVC）」「音声認識（ASR）」「チャット読み取り（OCR）」です。コントロールパネルのスイッチ、設定のページ、ホットキー、利用者向けマニュアルで同じ名前を使います。

1行に収まらないときは括弧の前で折り返し、語の途中では折り返しません。利用者を案内する文では省かない名前を引用します。

設定のメニューでは括弧を省きます。省いた括弧はメニューのツールチップと読み上げ名、ページの見出しに残します。

### 通知

通知は操作部品を覆いません。

- コントロールパネルでは上の停止の操作の下に出します。
- メインウィンドウでは下部バーに1件ずつ1行で出し、取り消せる操作には「元に戻す」を付けます（2026-12-23の決定）。置く幅が足りないときは、バーのすぐ上に全文を出します。

同じ通知は重ねません。続いている失敗の通知は、閉じるか失敗が終わるまで残します。

通知の履歴はメモリに持ちます。回復の知らせが失敗の知らせに置き換わる前に、失敗を履歴に残します。

履歴には経過時間を示し、絞り込めるようにします。グラフに重ねて出し、「すべて停止」は隠しません。

### ツールチップ

ツールチップは操作部品にポインターがあるあいだと、キーボードのフォーカスがあるあいだに開きます。押すかEscapeで消えます。収まらないときは別の側に出し、ウィンドウの外へは出しません。

操作部品に見えている言葉は繰り返しません。ツールチップの言葉は操作部品の読み上げの名前か説明にも入れます。

## 設定画面の役割

本文の幅は100%で800論理ピクセルまでとし、上限は文字の大きさに合わせて変えます。群のあいだは余白で分けます。

ホバーとキーボードのフォーカスはスイッチまで含めた行の全体に付けます。同意、失敗の理由、再起動とキーの案内は見える場所に置きます。

設定のページには5つの役割があります。どれも読まなくても見分けられるようにします。

| 役割 | 100%での見た目 | 使うところ |
|---|---|---|
| ページの名前 | 18px / 600、本文の色、ページの先頭 | ページ |
| 群の題 | 15px / 600、副次の文字色、群の地の上 | 設定のまとまり |
| 項目名 | 14px / 500、本文の色、折り返す | 1つの設定の名前 |
| 一般的な説明 | 12px / 400、説明の文字色、項目名のあとのヒント（「原則」を参照） | 設定が何をするか。どのPCでも同じこと |
| 環境の読み出し | 13px / 500、`surface`の地、周囲1pxの細い枠線（左の太い帯なし）、角丸8px | このPCとこのセッションの今の状態。GPUとメモリ、サーバーの状態、取得の進み具合、モデルの対応 |

群の行は角を丸めた1つの地に載せ、枠も行のあいだの線も引きません。枠は1つのモデルのような実体のあるまとまりにだけ付けます。

読み出しは状態を言葉で書きます。色はその言葉を繰り返すだけで（稼働中はアクセントの色、警告は琥珀色、失敗は赤）、言葉の代わりにはしません。読み出しや注意枠に左端の太い色付きバーは使わず、言葉とアイコンと控えめな枠線で区別します。

### 設定以外の画面の型

設定ページ以外の画面では、狭い幅、長い同意文、時間制限のある操作、VRの操作に合わせて次の方針を加えます（2027-01-02の決定。正は実物の画面と保守担当者の最新の決定であり、この文書の位置づけは変わりません）。

- **狭幅ドロワーの圧縮（型7）**: ノード詳細ドロワー（398px）などラベル列が200px未満の画面では、行ごとのインライン説明を項目名横の情報の印（ツールチップ）へ移します。共通設定の出所は見出し横と変更行だけの「個別」ピルで示し、単位は数値欄の末尾に寄せます。
- **同意ダイアログの3層構造化（型8）**: 長い同意画面は、(1) 事実グリッド（容量・ライセンス・取得先・メモリ目安）、(2) 枠線付きカード内に常時表示する必須条件（利用規約・禁止用途・クレジット条件・VRAM要件・通信注意を役割ごとに改行）、(3) 「内訳」折りたたみ内の技術詳細（CER測定値・変換者・URL・ハッシュ）の3層に分けます。
- **即時操作面とVR面の直表示（型9）**: 小さな画面や時間制限のある操作面では、送信失敗をホバー必須のツールチップだけに隠さず、出力先と短い理由を1行で直接示します（詳細はツールチップに置ける場合のみ併記）。時間制限のあるインライン確認ポップオーバーは他のパネルに被らない位置（ボタン直上）に出します。VRオーバーレイでは情報の印への依存を避け、短いバッジか1行の案内で完結させます。
- **空状態とフロー選択（型10）**: 空状態は見出し1行、主行動ボタン、ボタンと重複しない1行ヒントまでに絞ります。テンプレート選択は長い経路文の省略を避け、ポート色のミニノード連鎖で配置を示します。
- **バッジ・ピルの文字数上限**: バッジ、ピル、見出し右端の状態語は原則8〜10字以内・改行禁止とし、補足は隣接する情報の印または下段の控えめな1行案内へ分けます。

### ページの並び

ページは最初に使うときに要るものから始めます（#554）。先に要るものは何も開かなくても見えるようにします。好みで一度だけ決めるものは最後に回し、「詳細設定」の折りたたみに入れます。

設定の置き場は1つです。別のページから触れるときは行のボタンでそのページを示します。

ボタンにはメニューと同じページの名前を引用し、そこで何をするかを「「高度な設定」で送信先を変更」のように書きます（#537）。操作だけを書くと、その場で変わるように読めてしまいます。

### 保存

どの設定も自分で保存します。保存のボタンも「保存しました」の知らせもありません（#1111）。

- 文字の欄は検査を通った値をEnterかフォーカスが外れたときに保存します。Escapeで保存済みの値に戻します。
- APIキーはEnterを押したときだけ、表示している接続先に保存します。欄やページを離れてもキーは送らず、入力した内容は捨てます。保存したキーを消すには削除のボタンを押して確認します。
- スライダーは離したときに保存し、キーボードで動かしたときはすぐに保存します。選択とスイッチはすぐに保存します。
- 一緒でないと働かない欄はまとめて保存します。TLSの証明書とキーや、メッセージの形式の各部分です。
- 空の欄では、空が何を意味するかをプレースホルダーで伝えます。今の既定値、「未設定」、値の範囲や形のどれかです。見本は「例」で始め、使っている値に見えないようにします。キーの欄にはキーらしい見本を出しません。
- 欄が受け付けない値は送りません。何が違うかを欄の下に言葉で書きます。中核が断ったときも同じ場所に書きます。
- 保存を待っているあいだも欄は使えます。その間の編集は、前の保存が終わってから保存します。
- 5秒以内に返事がなければ、保存できなかったことを欄の下に書きます。欄はもう一度編集して保存できます（#1332）。
- 受け付けられない値を残したままページを離れると、その値は捨てます。確認は出しません。

ページを開いただけでは何も保存しません。1つの欄を保存しても、機能の動き方は切り替わりません。「直接音声にRVCを使う」のような切り替えには専用のボタンを置きます（#436）。

キーを決めるページ（「ホットキー」と「定型文」）にフォーカスがあるあいだはホットキーを止めます。押したキーでほかの操作が動かないようにするためです。別のページへ移るか別のウィンドウに切り替えると、保存したキーに戻します。

翻訳、音声認識、おしゃべりAIのページでは、APIキーの入力欄の近くにEnterで保存することを表示し、ほかの変更の自動保存はページ見出しのツールチップで説明します。ほかのページでは、変更がすぐに反映されることを見出しのツールチップで伝えます。

再起動を待つ変更があるあいだは、そのことを警告の色で書きます。変えた設定には「再起動が必要」の印を付け、その下に「今すぐ再起動」の普通のボタンを置きます（#1533）。自動では再起動しません。

### ミュートと停止

ミュートの名前はどこでも「ASTAROTの音声出力をミュート」です（2026-12-01の決定）。何が止まるかを名前で伝えます。

止まるのはASTAROTが出す音声で、仮想マイクへ流れるおしゃべりAIの声も含みます。認識、翻訳、文字の送信は続き、マイクも止まりません。

この名前を設定の行、トレイのメニュー、ボタンの読み上げ名に使います。収まらないボタンには「ミュート」と書き、ミュートしているあいだは「ミュート中」と書きます。

ミュートは押したままになるトグルで、押しているあいだは琥珀色です。今の経路で何が止まるかはツールチップに書きます。

停止の名前も1つで、「読み上げを停止」です（#476）。読み上げている声を止め、待っている読み上げも消します。読み上げのスイッチとミュートは変えません。

- 設定では、止めるものがあるあいだだけ上のバーに出します。消えても場所は空けておくので、ミュートは動きません。
- コントロールパネルではいつも同じ場所に置き、止めるものがなければ半分の濃さで描きます。押すと「止めています…」「止めました」と言葉で答えます。
- ノードグラフに「読み上げを停止」はなく、下部バーの「すべて停止」を使います。

「すべて停止」はファイルへの保存も終えるので、止める前に確認を出します（2026-12-23の決定）。確認には止まるものを並べます。止めると答えるまでは何も止めず、Escapeで取り消せます。結果は下部バーに書きます。

おしゃべりAIの声は「読み上げを停止」ではなく専用の帯で止めます（2026-11-29の決定）。帯には「対話を終える」と「応答を止める」があり、話し終わりを待つサービスでは「話し終えた」も出します。代理会話では「答えを止める」「再開」「代理会話を終える」を出します。

## 高さと奥行き

操作部品は余白とそろえ方と控えめな地でまとめます。普段のフォームに飾りの影を付けません。

ダイアログの範囲は暗くした背景で示します。ダイアログには縁を付け、影は付けません。一度に見せるダイアログは1つです。

## 形

操作部品の角はゆるく丸めます。角丸は`rounded`の段（2、4、8、12px）から選びます。例外は棒や溝の丸い端（高さの半分）とチャットの吹き出しのプレビューです。

ウィンドウの角の形は利用者の設定を保ちます。

## 部品

画面の部品はcrates.ioの`segal-cpui`から使います。新しく作る前に、使える部品がないかを確かめます。ほかのプロジェクトのコードはライセンスを確かめて記録してから写します（`docs/internals/licensing.md`）。

### 操作部品

1つの働きには1つの部品を使います（#436）。

- 設定のオンとオフはスイッチです。チェックボックスは同意を確かめるときと、一覧からいくつか選ぶときに使います。
- 設定の行では操作部品を右端に置き、どの行も1本の縦の線にそろえます。幅が700pxより狭いウィンドウと、項目名と操作部品が横に並ばないときは縦に積みます。縦に積んだ行では操作部品が項目名の下に来ます。
- ボタンと欄の高さは40px、小さいものは32pxです。
- 一覧から選ぶ部品は欄と同じ見た目にします。欄より長い値は中で省略し、全体をツールチップに出します。
- パスの欄の横には「ファイルを選択」か「フォルダーを選択」のボタンを置き、OSの選択画面を開きます（#1231）。パスは欄へ直接入力することも貼り付けることもできます。

### ボタン

- アクセントの色で塗ったボタンは開始や同意のようにダイアログやフォームの目的になる操作に使います。ほかの操作は輪郭だけか地のないボタンにします。
- 何かを止めるボタンと取り除くボタンは、塗りのない赤い文字です。止めるものがないあいだは半分の濃さで描き、場所とフォーカスとツールチップは残します。
- 下部バーの「すべて停止」は赤い四角のアイコンで、ボタンの地は塗りません。ポインターを重ねるとほかのボタンと同じ地が出ます。
- 取得の前に確認の画面を開くボタンは「取得内容を確認」です。アクセントの色では塗りません。その画面のボタンを押すまで何も取得しないためです。
- グラフの操作は枠のないアイコンです。名前はツールチップと読み上げ名に入れます。

### 変わる部分の場所

操作部品を押しても、返事が来ても、まわりのものは動きません（#912）。一覧の行は状態が変わっても高さと位置を保ちます。出たり消えたりするボタンの場所は空けておきます。

### モデルのカタログ

カタログはモデルをカードか一覧で並べます。どのモデルも名前、ライセンスと大きさ、注意、状態、進み具合の順に示します。カードの主な操作は1つで、読み上げ名にモデルの名前を入れます。

PCにあるモデルはカードから使えます。PCにないモデルは取得の確認の画面を開きます。

その画面では大きさ、ライセンス、制限、接続先を示してから同意を求めます。同意するまで何も取得しません。

アプリが薦めるものには名前のあとに「（推奨）」を付け、その下に理由を書きます（#1514）。どれだけ快適に動くかはPCによるので、理由は目安です。

### 確認

次の操作の前には確認します。

- 会話の記録を消す
- モデルの取得をやめる
- 保存したキーを消す
- 作業中に終了する

フォーカスは安全なほうに置き、Escapeで取り消せます。何が失われるかを質問に書きます。字幕の初期化のラベルには両方の表示の名前を入れます。

### 起動と準備

起動画面はありません。中核が起動しているあいだは、どの段まで進んだかをコントロールパネルに示します。その下の操作部品の位置は変えません。

起動に失敗したら、理由と次にすること、やり直しと終了のボタンをダイアログに出します。

準備の案内は、段ごとに何が足りないかを示します。案内から開いたページには、案内へ戻る道を付けます。案内だけでは何も取得せず、どの機能も始めません。

案内の質問と段は、1つずつ別の枠に入れます。枠の先頭には番号と名前を置き、番号は示しているものだけを数えます。段の状態は右端に置き、縦にそろえます。枠の中では、見つかったものをふつうの行で、対応が要るものを読み出しで示します。枠は段を表すので、進み具合は枠にせず、枠の上に線で示します。

### 言葉

- 英語の見出し、ラベル、選択肢は文の形で書きます。大文字を保つのは名前と略語だけです（VRChat、OBS Browser Source、API key）。
- 利用者に向けた文では「お使いのPC」と書くか、なくても通じるなら省きます。「このPC」とは書きません（#437）。<!-- writing-exempt: 決まりが禁じる形を引用しているため -->
- エンジンが内部で使う値は画面の言葉（「CPU」「自動」）で示し、IDのまま出しません。
- 試したことは、どのGPUで試したか、何をまだ確かめていないかのように利用者の言葉で書きます。試験の記録の形にはしません（#472）。
- 日本語と英数字の名前のあいだに空白を入れません。英単語は名前でなければ訳します（#476）。ほかの決まりは[日本語のガイドライン](docs/writing/japanese-guideline.md)にあります。

### 動き

動きには`segal_cpui::tokens`の`SegalMotion`を使います。`fast`は0.12秒、`normal`は0.20秒です。

動きで示すのは、どこから出てきたかと操作が効いたかと次にどこを操作するかです。飾りには使いません。

操作部品は押すとすぐに色が変わります。中核を待つ操作は、押すとすぐに処理中の状態を示し、終わるまで続けて押しても何もしません。

動きを減らす設定（`reduced`）では何も動かしません。動きで伝えていたことは動きなしで伝えます。グラフの線に沿って描く流れも止めます。

## 利用者向けマニュアル（site/）

マニュアルは同じDark Studioの方向で作った読むための場所です（2026-11-15に選びました）。アプリの見た目は外枠だけに使い、読む列は落ち着かせます。

1行は日本語で約40文字です。フォントは読む人のものを使い（ウェブフォントは使いません）、コントラストを十分に取ります。

### 配色

- マニュアルではアプリのテーマ「Graphite」とその明るい配色を使います。`tools/site_tokens.mjs`が両方の配色を役割ごとのトークンとして`site/theme/tokens.css`に書き出します。Pagesのワークフローがそのファイル、色相と彩度の決まり、コントラストを確かめます。マニュアルの部品は役割のトークンだけを使います。配色は読み手のOSが選び、上部のバーには切り替えのスイッチがあります。
- Rspressはブランドの色を文字として描く（いまいるページ、ホバー、検索で一致したところ）ので、どちらの配色でも文字として読める`state-active`を使います。ボタンの塗りは`primary`です。

### ページの部品

- マニュアルの特徴になる要素は、声と文字の機能のページと音声経路のページの上部にある経路の帯です。声や文字が通る段階を並べ、そのページの段階をアクセント色の枠で囲みます。レーンは向きで色分けしません。送るものを運ぶか、返ってくるものを運ぶかは、レーンの名前が伝えます。ページは自分の経路をfront matterで指定します（`route: tts`）。経路は`site/theme/lib/routes.ts`にあります。
- 区切りの見出しは題の右へ細い線を引いた形です。上には線を引きません。
- 注意の枠、「必要なもの」の行（`<Needs>`）、折りたたみは、持ち上げた面の上に置き、周りを細い線で囲みます。状態の色は題と枠線の色合いに出し、警告は琥珀色、危険は赤にします。太い横の帯は使いません。
- 機能の短い一覧は`<FeatureRows>`にします。リンクになる名前を独立した列に置き、何をするかを1行で書きます。

### ホームページ

- ホームページの製品名は最大の大きさの単色の文字にします。ボタンは両端の丸い形ではなく操作部品の角丸（8px）を使います。
- その下では、それぞれの機能の横にその経路の短いループを置きます（ホームページのfront matterの`showcase`）。ループはRemotionで`site/motion`から`site/public/motion/<lang>/`へ書き出します。機能ごとに1つの具体例を描き、信号が届くにつれて図が1部分ずつ伸び、読めるだけの時間止まったあと消えて、ループは空の状態から始まります。読者が再生ボタンを押すまで、完成した場面を静止画で見せます。意味を伝えるのはループの横の文で、ループは文にないことを伝えません。

## することとしないこと

- モデルの取得の同意、独立したスイッチ、停止とミュートの振る舞いを保ちます。
- 日本語のラベル、長いパス、キーボードでの移動、狭いウィンドウを実際の部品で確かめます。
- 設定済み、処理中、稼働中、失敗の状態を区別します。
- 配置で意味が伝わるところに、補助のラベルや常に見える説明を足しません。長い説明はツールチップに入れます。
- フォントを外部から取り寄せません。UIのフレームワークはCPUIのほかに入れません（ADR-021）。
- 接続、モデルの準備、マイクの動作を、飾りの印で動いているように見せません。
