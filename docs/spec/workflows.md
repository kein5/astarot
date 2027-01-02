# Workflows: the route graph and its operations

[日本語版](#ワークフロー経路グラフの画面と操作日本語版)

This page is the reference for the main window from 0.10.0: the route graph, the list of workflows and what each operation does. Other pages link here instead of describing the screen again. The look is in `DESIGN.md`, the files and the settings keys in [Data formats and storage](data-and-persistence.md#workflow-preferences-and-consent), how a message is accepted and delivered in [Cross-cutting behavior](cross-cutting.md#accepting-and-outputting-messages), and the steps for users in the [user guide](../../site/en/features/io-flow.md).

The screen is `NodeGraphView` in `native/ui/src/node_graph.rs` and the files in `native/ui/src/node_graph/`. The rules for nodes and wires are in `native/core/src/controller/messages/plan/free_graph.rs`, and starting, stopping, ordering and deleting are in `plan/workflow.rs` in the same folder. The UI calls these functions of the core directly, so most operations on this page have no entry in the [IPC endpoint list](reference/ipc-endpoints.md).

## Terms

| Term | Meaning |
|---|---|
| Workflow | A named set of nodes and wires that decides where each input goes. It is saved as `<id>.astarot-graph.json` |
| Default workflow | The built-in workflow at the top of the list. It is made from the current settings, cannot be edited, and is the one in use after each launch |
| Node | One input, one processing step or one output on the canvas |
| Wire | A connection from an output port to an input port of the same type |
| Open | The workflow is on the canvas. Opening one changes nothing that runs |
| Applied | The workflow decides the routes. One workflow is applied at a time |
| Running | The workflow was applied and has not been stopped since, or one of its inputs or outputs is working. The row's switch is on |
| Unsaved | The open workflow has edits that its file does not have, or was never saved. Only the open workflow can be unsaved |

The code also calls a workflow a "plan" or a "project".

## The main window

The main window opens on the graph. A sidebar stands at its left and a bottom bar at its bottom.

| Place | What it does |
|---|---|
| Sidebar, list | Chooses, starts, finds and arranges workflows ([The list of workflows](#the-list-of-workflows)). The search is at the right end of the first row. A press on the heading folds the list, as the arrow at its right end shows, and "+" appears beside the arrow (decided on 2026-12-24) |
| Sidebar, setup card | Shows how far the setup is, above the page buttons, until it is dismissed. It is folded when the app starts, and is then an icon in as many parts as there are steps, a bar, the count of the features that are ready, such as "0/4", and an arrow. The tooltip says that they are of the setup and gives the next step. A press on the row, or Enter or Space on the arrow, unfolds it: "Dismiss setup card" appears as an icon beside the arrow, and below the row stand the shortcut to the setting the next step waits for and "Review setup" (decided on 2026-12-23). In the collapsed sidebar the card is a disc that opens the setup status |
| Sidebar, page buttons | Open the log (UC-27 in [Use cases](use-cases.md)) above the separator, or Models, Hotkeys, Resources and Settings below it. The open sidebar has their names beside the icons, the collapsed one the icons alone, in the same places (decided on 2026-12-23). In the collapsed sidebar, the workflows share one icon: its mark shows the state of the one that is on, its tooltip gives the name and the state, and pressing it opens the list as a page. The open sidebar has the heading "Workflows" there, without the icon (decided on 2026-12-24) |
| Commands above the canvas | At the upper left, the open workflow in one group (decided on 2026-12-23): its mark, its name with a dot while it has unsaved edits, "Save workflow" and "Apply this route" as icons, and a menu to rename or duplicate it or to discard its changes. The two icons keep their places: the step that comes next has the accent, and one with nothing to do now is faint and gives the reason in its tooltip. The tooltip of the name has the whole name and the state in words. The group is as wide for every workflow, so that what stands after it does not move. Then "Add node" as a button of its own, and undo, redo and search in one group (decided on 2026-12-23). In a narrow window the name is cut and "Add node" shows its icon alone, and then the commands go on a second line. A window too low for that keeps one line in view and scrolls to the rest. The [language preset of the workflow](#language-preset-of-the-workflow) is at the right end |
| Commands over the canvas, lower left (decided on 2026-12-23) | Zoom in and out with the percentage between them, which returns to 100%, fit all nodes, center the selected node, and a menu for the wheel's behavior and the flow animation |
| Bottom bar | One low line with what concerns the whole app, at its right: [notices and warnings](#notices-and-warnings), the icons of [what is live](#what-is-live), the bell with the notices so far, ASTAROT's output mute, and "Stop all" at the end. The settings have no mute in it |

Models, Hotkeys, Resources and Settings open over the current screen. Close the dialog to return to it. From the log, open a workflow row to return to the graph. Escape closes an open log entry first.

Models shows the catalog from Advanced settings. Opening the catalog or reviewing a model does not start a download. Escape closes the review first, then the catalog.

F6 moves the keyboard from one area of the window to the next, and Shift+F6 to the one before (decided on 2026-12-24). After the last area comes the first. The areas, in their order, and where the keyboard goes in each:

- **Sidebar.** The button of the screen that is open. For the graph it is the heading of the list.
- **List of pages**, while the settings are open. The page that is open.
- **What the screen shows.** In the graph it is the node that Tab stops at, and in the log and Resources the first button. In a page of the settings it is the control that had the keyboard last, or the first one.

An area without a control that takes the keyboard is passed over. The bottom bar counts as part of the last area, so F6 goes from there to the sidebar. The two keys do nothing while a dialog is open, while a hotkey is being recorded and while the input method has text that is not confirmed.

Resources shows how much GPU memory is in use, how much running everything is expected to need, and a breakdown by node: one line for each node that needs memory, with its state, its amount and a button that opens its details. The breakdown is of the workflow that is on, or of the open one when none is on. Nodes that share one model share one line. Measuring separates the parts of the app but not the nodes, so the amounts in the breakdown are estimates. Below are links to the resource settings and the model catalog. Measuring and the memory budget are in [Cross-cutting behavior](cross-cutting.md#initialization-offline-use-and-missing-capabilities).

In a window narrower than 680 px, or lower than 396 px without its title bar, the sidebar becomes a narrow strip by itself. This does not change the saved choice of the "Collapse workflows" button.

The user changes the width of the open sidebar at its right edge (decided on 2026-12-24): by dragging it, or with Left, Right, Home and End while it has the focus. A double click or Shift+Down brings back the width the sidebar has by itself. The width is kept as it is at a UI size of 100% and grows with the UI. It goes from the least that shows the heading and the setup card (`LEAST` in `list_width.rs`) to half the window, up to `MOST`.

The sidebar also becomes the narrow strip when a larger UI leaves a workflow's name less room than it has at 100% (decided on 2026-12-24). A name that is cut at 100% too does not count beyond what 100% shows of it. The tooltips of the strip give the names. "Expand workflows" then opens the sidebar as wide as it is at 100%, enlarged with the UI, and that becomes the user's width. Neither step changes the saved choice of "Collapse workflows".

### What is live

The bottom bar shows a small icon for each input and output that is live now, with the green mark of a running card (decided on 2026-12-23). It stands on the graph, on Resources and in the settings, and shows what the app measured, not what the open workflow would do.

| Icons | What is live |
|---|---|
| Inputs | The microphone, listening to others, reading the chat, Talk AI |
| Outputs | The VRChat chat box, the virtual microphone, the user's own speaker, the captions, files |

- Each icon is the one of its node, in the same color. A line separates the inputs from the outputs. The tooltip and the accessible name give both in words.
- Nothing stands there while nothing is live, or while the core does not answer.
- A voice that runs with no confirmed output has the mark for attention on the icon of the virtual microphone, and the words that others may hear it.
- In a narrow bar, the icons that do not fit are counted as "+2".

### Notices and warnings

Notices and warnings appear in the bottom bar, one at a time on one line (decided on 2026-12-23). What the core reports, the result of saving or applying, and what became of an edit, with a way to undo it, all go there. The control panel is a window of its own and shows the notices itself while it is open.

- **Order.** A state that is not known, a stop in progress and a stop that could not be confirmed come first and stay as long as they hold. A new notice comes next, the newest first. What only is so comes last: a phrase being recorded, a confirmed stop, no caption preview for lack of memory, or a microphone that waits.
- **How long.** A notice goes after 9 seconds, or when it is closed. A failure that lasts stays until it is closed or put right.
- **Room.** A long notice is cut and has all its words in its tooltip. With too little room for it, or beside a state that comes first, it stands right over the bar with all its words. While the list of the bell is open, only the list stands there, and a state stays in the bar, cut to fit.
- **The bell.** It opens the notices so far, the newest first, each with its kind, its words and how long ago it was. The result of the last stop is at the top. They can be searched and cleared. The list holds 32 and is not kept after the app closes. A dot on the bell means that the core reported something the user has not opened yet.

## The list of workflows

The default workflow comes first until the user deletes its row. The saved workflows follow in the order the user gave them. The open workflow comes last while it has no saved file.

- **Row.** A row holds a mark, the name and the switch. Under the name of the workflow that is on stand the [icons of its inputs and outputs](#what-the-graph-shows-while-it-runs) (decided on 2026-12-23). Rows are plain. Only the row of the open workflow stands on the theme's color, from its mark to its switch (decided on 2026-12-23). A row under the pointer gets a quiet ground. When the keyboard moves to a row, a ring goes around it and its color stays. A press adds no ring. A press in the gap between two rows still reaches a name. The switch is drawn smaller than those of the settings up to a UI size of 100%, and grows to their size at 125%. The area that takes a press is no smaller than theirs. The heading over the rows is as large as the names and differs from them by its weight. It reads "Workflows" at every UI size (decided on 2026-12-24), and its words start in line with the marks. It is no selected row: like the other rows it is plain, with a quiet ground under the pointer (decided on 2026-12-24). Pressing the name opens the workflow. The switch starts or stops it. The [mark](#what-the-graph-shows-while-it-runs) shows the state. A dot follows the name while there are unsaved edits. The tooltip and screen readers give the state in words: the number of nodes, how many of them run, the state of the microphone, and the inputs and outputs by name.
- **Commands of a row.** A right click or Shift+F10 opens "Rename", "Duplicate", "Export to a file" and "Delete workflow". The default workflow offers all except "Rename". A workflow that was never saved offers only "Rename" and "Duplicate". It goes away when the user leaves it without saving.
- **Order.** The user drags a row, or chooses the move command and uses the arrow keys, Enter and Escape. Only saved workflows move.
- **Search.** The magnifier opens to its left into a field and is the right end of it while it is open. The magnifier keeps its place, and nothing below it moves. The list then shows only the names that hold every word typed, whatever their case and width, and one line in words when there are none. Escape in the field, or the magnifier again, closes it and shows every row. A row moved while the list is narrowed goes beside the rows it was dropped between, past the ones that are left out.
- **Heading.** A press anywhere on the heading folds the list under it, and another opens it again (decided on 2026-12-24). It leads to no other screen. The arrow at its right end shows which of the two comes next, and takes the keyboard. "+" shows left of the arrow only while the pointer is on the heading or the keyboard is on one of its two buttons (decided on 2026-12-24). Its room stays, so nothing moves. A right click, or Shift+F10 on one of the buttons, opens the menu of the list (decided on 2026-12-24): "Sort by name", "Sort by newest", "New workflow" and "Import from a file". A sort changes the order of the saved workflows once, and "Restore the previous order" is there until that order changes again or the app quits. With fewer than two saved workflows there is nothing to sort, and the menu has only the last two. In the collapsed sidebar the icon of the workflows has the same menu, and "+" stays visible below it. The warnings under the list stay. Folding ends the search, and the search and "+" open the list. The app always starts with the list open. The page that the collapsed sidebar opens has every workflow, whatever is searched for or folded here.
- **Delete.** For saved workflows, the one that is open or applied, one with unsaved edits, one that cannot be read and one with a node this version does not know are not deleted. "Undo last deletion" brings the last one back until another is deleted or the app quits. The ID of a deleted workflow is never given to another one.
- **Delete the default workflow.** When it is stopped, the user can delete its row even with its graph open. The same confirmation and undo apply. If the graph was open, the first saved workflow opens without starting. With no saved workflow, the canvas still shows the settings route. The row stays out of the list across restarts and updates. The startup route and the templates stay available. The control panel and VR panel still show the route while it runs so the user can stop it.
- **Unreadable file.** A workflow whose file cannot be read has no row. A warning under the list gives its number, and ASTAROT does not write over the file. In the control panel and the VR panel, one that is on keeps its row, so it can be turned off there.
- **Unsupported nodes.** A workflow with a node this version does not know opens read-only, and its file stays as it is.

While a dialog is open, the switches of the rows are disabled.

### Exporting and importing

Both are dialogs of the main window (`node_graph/share.rs`). What a file holds is under [What is remembered](#what-is-remembered).

- **Export** is a command of a row and of the menu beside the name of the open workflow. It writes the saved version, and the dialog says so while there are unsaved edits. The dialog says that the file will hold the nodes and what it leaves out. It shows the names the user gave to nodes, and the languages and engines of the presets. "Check destination folder" looks up the folder of the path the user gave and shows it. Only then does "Export" write the file.
- **Import** is a command of the menu of the list. It takes the path of a file and saves its workflow as a new one, which is not started. Sending to VRChat stays off until the user agrees to it again. The graph opens the new workflow, unless that would lose unsaved edits. In that case it stays in the list.

## The control panel

The control panel follows the workflow that is on (decided on 2026-12-24). It shows the running workflow, else the one that is applied, and the default workflow at first unless its row was deleted (`native/ui/src/panel/workflows.rs`).

It is for quick operation only (decided on 2026-12-24): what needs more than one press is set in the settings or on the nodes.

- **The top.** "Mute" is an icon beside "Stop all", as in the bottom bar of the main window. No button here stops speech alone. The tray menu, its hotkey and the settings window have that, and turning text to speech off here ends it too.
- **The workflow.** Its row has its name, a button that opens it in the graph, and its switch. Turning the switch on applies the workflow, and turning it off asks what "Stop all" asks.
- **Its inputs and outputs.** Under the row is a line of icons (`native/ui/src/panel/strip.rs`), with the pictures of the [bottom bar](#what-the-graph-shows-while-it-runs): Mic input, Listening and Chat reading (OCR), then Translation, then the VRChat chat, Text to speech (TTS), Voice changer (RVC), the caption overlay and the files. Each icon shows its state, and a press turns that one on or off. In color on a tint it is on, with a green mark while it runs. Gray, it is off. A turning mark means that it is on its way, a red one that it failed, and a pale icon that something it needs is missing. The name and the state in words are in the tooltip, and screen readers read them. In a saved workflow, only what its switched-on nodes use has an icon. The default workflow stands for the settings and has all of them. Where one line has no room, the icons go on in the next one.
- **What does not turn on.** Pressing a pale icon says under the icons what is missing, with a link to where it is set up. A refused start is said there too. A refusal that is about no icon stands above them.
- **Sending to VRChat.** The icon turns `SEND_MESSAGE_TO_VRC` on only when the user has turned it on in the settings before (`SEND_MESSAGE_TO_VRC_CONFIRMED`) and the node of the workflow has its consent. Otherwise nothing is sent, and the line under the icons leads to the setting or to the graph. No consent is given on the panel.
- **Files.** The icon is there while the workflow has a file output, while files are being saved, and while there is something to say about saved files. It is no switch. A press opens "Saving to files" in the main window (`native/ui/src/node_graph/save_files.rs`), which has the folder, "Check destination folder", "Start saving the selected outputs" and the warnings. Only "Stop all" ends the saving.
- **Outside the workflow.** A feature that is on although no node of the workflow uses it has its icon too, so it can always be turned off here. So has one that a hotkey asked for and that did not start, with the reason.
- **Other workflows** opens to a row for each of the rest, with small icons that only show the state of one that runs something.

The panel saves no workflow, and it has no language, device or model settings. A saved workflow keeps its own languages, which are changed in the graph. The languages and the translator of the default workflow, which new ones start with, are set in "Languages of the default workflow" at the top of the Translation page. The saved phrases, the field for a message and the strip of Talk AI do not depend on the workflow.

## Creating a workflow

The applied workflow registers enabled hotkey triggers after saved shortcuts. A queued press belongs to the delivery epoch in which the shortcut was bound. A change of workflow invalidates it.

Audio level triggers use the RMS level of unmuted microphone or speaker blocks during recognition. The threshold is in dBFS relative to 32768. A meter alone supplies no events. Automatic triggers cannot start screen capture.

"+" in the sidebar opens the templates (`WorkflowTemplate` in `free_graph.rs`), including an empty one. The name starts as the name of the template, with a number when another workflow has that name ("Captions only 2"). The user can change it, and presses "Create". A name has up to 64 characters, no control characters, and is not the name of another workflow. Renaming a workflow has the same rules (`workflow_name.rs`).

- All nodes in a bundled template start on. Creating the workflow does not start it.
- No device is chosen for the user, and no consent is filled in.
- The new workflow opens unsaved.

When the user applies "Captions only", setup lists speech recognition, the microphone and captions. The template's translation node stays on. The direct path from speech recognition to captions works without a translation model. If the user breaks that path or adds another output such as VRC chat, setup shows the general checklist.

Duplicating a workflow also opens an unsaved one. The copy keeps the nodes, wires and widths, and drops every consent. It is called "Copy of" and the name of the original, with a number from 2 when another workflow has that name. A name that would be longer than 64 characters loses the end of the original's name. The default workflow cannot be edited, so its first edit opens a copy and goes into that. Above the canvas it has "Edit a copy" where the other workflows have "Save workflow", and no menu. When the open workflow has unsaved edits, creating or duplicating a workflow [asks about them](#editing-and-saving) first.

## Editing on the canvas

### The card of a node

A card has the same parts on every kind of node (decided on 2026-12-23 and 2026-12-24). `segal_cpui::node_card` draws them.

- **Header.** A darker band holds the icon of the kind of node, its name and its switch at the right.
- **Icon.** The icon and its color say what the node does. Nodes that do the same share them, whichever engine or runtime they have, and the name says which that is (decided on 2026-12-24). `kind_glyph` in `native/ui/src/node_graph/catalog.rs` gives each role its icon. Every place that stands for a role has the same one: "Add node", the details, the rows of the workflows, the bar at the foot, the VR panel, the menu of the settings and the log.
- **Ports.** Under it, inputs are on the left edge and outputs on the right one. All ports are circles of the same diameter. A ring around a center dot marks an input that accepts multiple wires. Single inputs and all outputs are solid. Color identifies the data type. Hovering enlarges the port. A halo marks the snapped or keyboard-selected target. While dragging or using `C`-key wiring, the target port previews whether releasing adds a connection or replaces an existing single-input wire (drawn dashed). Converging wires fan out cleanly along the port so each wire can be hovered, selected and deleted on its own.
- The first time the empty list of incoming wires comes into view, it explains how to drag a wire to the input on the left of a card. The hint stays until the user leaves the empty list. Other workflows share this preference.
- **Foot.** The mark of the state is at the left. Words follow it only when there is something to say: what is missing or holds the node back, a failure, a start in progress, recording outside the node, or who gets what a running output sends. A card at rest has no words, and never says what is chosen for it. Words with an arrow after them are a button that leads to where what they say is changed. The tooltip and screen readers have the state and the choices of every card in words.
- **Settings.** The arrow in the lower right corner opens them between the ports and the foot, one row for each: what can be changed as a field, and the choices that are only shown, such as the model, as a value. "v" opens and "^" closes, and the arrow stays in the lower right corner as the card grows. A second press within half a second (`SECOND_PRESS`) at the same place does nothing, as another control has come to stand there. A node with nothing to show has no arrow.

A card starts closed, and its height then depends only on the number of its ports.

### With the pointer

| Operation | Result |
|---|---|
| Press a card | Selects the node and opens its [details](#node-details) |
| Press the name on a card | Renames the node in place |
| Drag the name on a card | Moves the card, as a drag of any other part without a control does. The pointer is a hand over the name of a card that can be moved |
| Press the switch on a card | Turns the node on or off in the open workflow |
| Press the arrow in the lower right corner of a card | Shows or hides the settings of the node in the card |
| Press "All settings" under the settings in a card | Opens the [details](#node-details) of the node |
| Drag the right edge of a card | Changes its width |
| Drag from a port to another port | Connects them. The wire snaps to a port that can take it |
| Escape while dragging a wire | Cancels the preview. Releasing the button makes no connection and opens no dialog |
| Drag from a port and release over empty space | Opens "Add a node" with the kinds that fit the port |
| Double-click empty space | Opens "Add a node" at that point |
| "Add node" and a kind | Waits for a click on the place for the node, and says so at the foot of the canvas (decided on 2026-12-24). "Cancel" there and Escape end it. The node is selected once it is placed, and its details stay closed unless they were open |
| Shift and drag over empty space | Selects several nodes, which can be aligned, duplicated or deleted together |
| Press a wire, then its × or Delete | Removes the wire |
| Drag empty space, or drag with the middle button | Moves the view |
| Wheel | Zooms, or moves the view when the user has switched the wheel to that. Ctrl and the wheel, and a pinch, always zoom |

The user zooms from 22% to 180% (`ZOOM_MIN` and `ZOOM_MAX`).

"Fit all nodes in view" always shows the whole graph (decided on 2026-12-24). It fits every card, with its open settings, into the canvas beside the view commands and an open panel, and leaves a quarter of that room free. A graph that does not fit there at 22% takes more of the room, and then goes below 22% until all of it shows. From there the user can only zoom in. Below 5% the cards stay at that size and only stand closer together. The view of a workflow opened for the first time is this one too, and the view is kept with its zoom.

In a window 620 px wide or narrower, the nodes stand in one column in three groups: outgoing, incoming and file outputs. In each group, the built-in nodes of the default workflow and its copies follow the flow, and nodes from a template and added nodes come after them in the order of their IDs (`FreeGraph::logical_order`). The view commands are not shown.

### With the keyboard

| Key | Result |
|---|---|
| Arrow keys | Move the focus between nodes, in the order of `FreeGraph::logical_order` |
| Enter, Space | Open the details of the node |
| Shift+Left, Shift+Right | Change the width of the card. Shift+Down returns it to the default |
| C | Starts wiring from the node. The arrow keys or Tab choose the port, Enter or Space connects, and Escape cancels |
| Delete, Backspace | Remove the node that has the focus, the selected wire, or the nodes selected together |
| / | Opens the search |
| +, -, 0, . | Zoom in, zoom out, fit all nodes, center the selected node |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |

In the one-column view, the width keys, C and the zoom keys do nothing. Escape closes one thing at a time: the dialog, then an open menu or list, then placing, renaming or wiring, then the details. The selection stays.

### Node details

The details stand at the right of the graph, or at the bottom in a window narrower than 960 px. The heading holds the node's switch and the button that closes them. Under it come, from the top:

- The state: whether the node runs, what makes a stopped one run or why it cannot, and the memory it is predicted to use. Where something is to be put right on another page, a link leads there, such as to "Resources" for a node stopped by safe mode.
- "Model", for a node that runs with speech.cpp: the models to choose from, described below.
- "Main settings": the same fields as in the card, for the kinds that have some. A translation node has its language preset (1 to 3) here.
- "Route & behavior": the destination of the output, and whether the route is on. A translation node also has whether it translates.
- "File outputs": which files the input is saved to.
- "Layout & settings": the position, and links to the model catalog and to the settings page of the feature.

The switches of the route and "File outputs" appear only for the built-in input, recognition and translation nodes of the default workflow and its copies, not for nodes from a template or added nodes.

The buttons at the foot duplicate or delete the node, and connect it with the keyboard as the C key does. In details 440 px high or more, at a UI size of 100%, the state and these buttons stay in place while the rest scrolls. Lower ones scroll everything under the heading.

The predicted memory is that of "Resources" (`Core::resource_outlook`), read again every 5 seconds while the details are open. Without a measurement, the figure of the chosen model's card stands in, or "Not measured".

#### Choosing a model

The list has one row for each model, with its license, the size of the download, the memory it takes, and whether it is recommended (`ModelDownloads::choices` in `native/ui/src/model_downloads/choices.rs`). The models on this PC come first, then the recommended ones. The rest open with a press. Only the default file of a model is listed. Its other files are in the model catalog, which a button under the list opens.

- A press on a row on this PC chooses that model. The arrow keys never do.
- The model is one of the common settings, not a part of the workflow, so a choice holds in every workflow. The list says so. A recognition node that hears only the "Listening" input sets the model of "Listening", and any other sets the model of the microphone.
- "Get" opens the [confirmation of the download](../internals/model-downloads.md) with the license and the size. Nothing is downloaded before the user agrees there.
- While the server that uses the setting runs, no model can be chosen, and the list says why. It also says when speech.cpp is an external server in the settings, so that these models are not in use.

Only the nodes of speech.cpp have this list. The models of the other nodes, and the engine of translation, are set on the settings pages, and the card shows the choice in use. A device, a language preset, a voice, the pitch and the retrieval blend belong to the node. The card and the details change the same value ([Data formats and storage](data-and-persistence.md#workflow-preferences-and-consent)).

### Language preset of the workflow

"Workflow language preset", at the right end of the bar above the canvas, sets the preset of the whole workflow (`Project::tab`). It is the value for every translation node without a preset of its own, and for speech recognition whose text goes through no translation node.

- Pressing it opens a menu with the three presets, their languages and their translators. A workflow takes the languages of the settings when it is made. Changing the settings later does not change them, and the menu says so for a saved or new workflow.
- "Use current language settings", below the presets, gives the workflow the languages that the settings have now, in all three presets (decided on 2026-12-23). The chosen preset, the presets of the nodes and the translators stay. The default workflow follows the settings and does not have this command.
- The command is off, and says why, when the workflow already has these languages. It is also off when a preset the workflow uses has another translator in the settings: such a workflow cannot be applied. That is so when its translator does not support the new languages, because the settings then change to local translation. ASTAROT never changes the translator of the workflow here.
- A choice is an edit of the workflow like any other: it can be undone, and it takes effect once the workflow is saved and applied. Choosing the preset in use changes nothing. On the default workflow, a choice makes a copy and changes the copy, and the menu says so.
- Nodes with their own preset keep it. The menu says so when the workflow has one. "Use workflow's preset" in the details of such a node returns it to this value.
- The field is off while the workflow cannot be edited.
- In a narrow window the field drops its name first, then shows the number alone. Its tooltip and accessible name keep both. When even the number has no room beside the commands, the field moves to a line of its own.

### Editing and saving

Edits stay in memory until the user saves, with up to 64 steps of undo (`MAX_UNDO`). "Save" writes the file, and needs a name. "Discard changes" returns to the saved version after a question. Only the graph edits and saves a workflow.

There are no drafts. When the user leaves a workflow with unsaved edits, the graph asks whether to save, discard or go back (`leave.rs`). A name or a setting still being typed counts as an edit. These steps leave a workflow:

- Opening, creating or duplicating a workflow, and renaming one that is not open.
- Opening the settings.
- Quitting or restarting the app.

"Keep editing" and Escape change nothing. The edits and the undo steps end when the user leaves. Closing the window with the app in the tray asks nothing and keeps the workflow open.

Saving does not apply a workflow. When the file of the open workflow has changed in the meantime, the graph loads the new version only if no edit would be lost. Undone edits count, and so does a node name still being typed. Otherwise the edits stay, and saving is refused until the user duplicates the workflow or discards the edits. No copy is made on its own.

A save that fails keeps the edits and says what to do about it. It waits half a second for another write in the settings folder, and then asks the user to save again a little later. When the disk is full, it asks for free space. For any other reason, it asks the user to check the folder and the name.

## Nodes and wires

`KNOWN_NODE_KINDS` lists the kinds this version reads. The picker starts with all available kinds from `ADDABLE_NODE_KINDS` and registered plugins. The six categories are Input, Recognition & Transform, Speech, Output, Triggers & Control and Extension. Ports can carry audio, text, events or images. Ports of the same type can have distinct labels, such as original and translated text on captions.

The left rail filters the list. All uses one or two columns depending on width. A single category shows descriptions in one column. Typing searches across categories without dropping the port filter or the restrictions of a dragged wire. Recent lists the last four distinct choices. Recent and Favorites last until exit and refer only to entries still in the catalog.

`FreeGraph::connect_ports` refuses a wire that breaks one of these rules, and the screen gives the reason:

- Both ends have the same type.
- A node is not connected to itself, and wires make no loop.
- Single-input ports (`core.asr.*`, `core.rvc`, `core.talk_ai`, `core.plugin`, audio outputs) take one wire and replace an existing wire on a second connection. Multi-input text ports (`core.chatbox`, `core.tts.*`, `core.caption`, `core.translate`, `core.glossary`, text `core.file.*`) accept multiple simultaneous wires without replacing existing ones. Output ports can branch to both a translation node and a direct untranslated destination (decided on 2026-12-25).
- What ASTAROT hears from others (listening and chat reading) does not reach an output that others in VRChat receive (the chatbox and the virtual microphone).
- No wire goes around the confirmation before sending and the word filter. The core applies both whatever the graph looks like.
- A file output of the default workflow, or of a copy of it, receives only from its own source. A file node from a template or added by the user takes any source.

Removing a node also removes its wires and does not join the nodes on its two sides.

### A kind for each runtime

Speech recognition and text to speech have one kind of node for each runtime, and the name of a node says what runs it: "ASR (speech.cpp)", "TTS (VOICEVOX)" (decided on 2026-12-24, [ADR-028](../adr/adr-028-node-kinds-by-runtime.md)). `RUNTIMES` in `native/core/src/controller/messages/plan/runtimes.rs` lists the kinds with the engine of each. "TTS (VOICEVOX)" runs VOICEVOX inside ASTAROT, and "TTS (external VOICEVOX)" uses the one the user starts.

- A node runs with the engine of its kind, whatever engine Common settings choose. The model, the processor, the address and the API key of that engine are those of Common settings. While the applied workflow uses another engine than the page of the feature shows, that page says so.
- The two inputs, "Microphone" and "Listening", can be recognized with different engines.
- The engine of a text to speech node reads Japanese. speech.cpp reads the other languages with every kind. An engine with voices of its own reads with the voice of its node (below).
- The services and "Custom" recognize on Windows only. On Linux "Add a node" does not offer them, and a node of a workflow made on Windows says so and does not start.
- A node of a service sends nothing until its API key is saved on the "Speech recognition (ASR)" page. Without one the card says "No API key" and the node does not start.
- The default workflow, the recognition of a template and the workflows saved before the split follow the engine of Common settings, and their nodes have the name of that engine. Saving a workflow gives its nodes the engines they have at that moment ([Data formats and storage](data-and-persistence.md#workflow-preferences-and-consent)).

### The voice of a text to speech node

A node of VOICEVOX, COEIROINK, AivisSpeech or SHAREVOX reads with one of the voices of its engine, and its detail panel has the choice (`SettingId::EngineVoice` in `native/ui/src/node_graph/node_settings.rs`, decided on 2026-12-24). The voice belongs to the node, like its device or its pitch.

- A node without a voice of its own reads with the one last chosen for its engine, and shows that one. "Use Common settings" takes the node back to it. A node never reads with the voice of another engine. With no voice at all, the card says "No voice selected" and the node does not start.
- What a voice asks of its user stands right under the choice: for in-app VOICEVOX the credit, the button to the terms, the conditions of the character and the limits, and for an engine that the user installed the reminder of the credit. The card has no room for them, so it only names the voice.
- An engine that the user installed is asked for its voices only when "Check again" is pressed. The list of in-app VOICEVOX is read from the voice packs on the PC when the panel opens. When a pack or the runtime is missing, the panel says so and leads to the "Text to speech (TTS)" page.
- That page lists the voices of the engine chosen there. While the node of the applied workflow has another engine and no voice, the page says so and leads to the node.

### Consent

Talk AI, the chatbox, Avatar Link and plugins (`requires_consent_kind`) are off when they are added. The first time the user turns on Talk AI, Avatar Link or the chatbox, "Confirm before enabling" lists what happens and has a check for each point. "Keep off" leaves the node off. For a plugin the question comes when its program is registered ([Plugins](#plugins)), and the node then turns on without one. The icon on the card of such a node has a shield: amber until the user has confirmed, and a quiet one with a check after that.

Avatar Link (`core.avatar_link`) has no ports. It uses the [avatar parameters](external-interfaces.md) in Experimental settings. A workflow without this node follows those settings alone. With one or more such nodes, at least one must also be on and confirmed. All share one OSC link. Stop all resets the values before closing OSC. Applying a workflow that allows the link opens OSC again if the experimental switch is on.

The Avatar Link inspector edits one list per workflow. All Avatar Link nodes must have the same `settings.phrases` array of up to 32 strings, or all must omit it. Slot 1 is the first entry. Empty slots keep their numbers. Shared presets omit the list.

The consent for Talk AI, Avatar Link and the chatbox is saved in the workflow. A copy, an import or a version of the text the user has not seen asks again. Avatar Link requires consent version 2 for menu phrases. A node with version 1 stays off until the user confirms again. The permission for a plugin is saved on the PC with the registered program, apart from the workflow. The plugin nodes of a copy or an import are off, and turning one on does not ask again on a PC where its program is registered and allowed. Turning on a Talk AI node does not start a conversation, which has [its own consent](cross-cutting.md#consent-and-sending-data-out).

## Applying and starting

The row's switch and "Apply this route" do the same (`Core::start_workflow`):

1. With unsaved edits, "Apply this route" cannot be pressed, and the row's switch asks for "Save and start", "Start saved version" (only when there is one) or "Cancel". When another workflow runs, the question names both. While something is live, the button reads "Stop and switch".
2. The core stops what runs and waits until the stop is confirmed.
3. The core checks that the workflow, its version and the translation engine are still the ones the user confirmed, and then applies the workflow. If anything changed, it applies nothing and says so.

**Turning a workflow on starts its microphone and Listening** (decided on 2026-12-24). Once the workflow is applied, each of the two starts if a path of switched-on nodes leads from its node into a speech recognition node (`recorded_inputs` in `native/ui/src/node_graph.rs`). The start has the rules of its switch in the control panel. If something is missing, such as a speech recognition model, the input stays off, a notice says what is missing, and the workflow stays on. A reason that both share is told once. When a speech recognition server on this PC was just stopped, the inputs wait until it has ended (`SpeechServers::recognition_ending`), because the core refuses a start until then. An input that waits does not start if anything was started or stopped in the meantime. The tooltip of "Apply this route" names the inputs that will start.

This holds for the main window, the control panel and the panel in VR. A launch applies the default workflow and starts no input. The two inputs can still be turned on and off by themselves, and there is no button for an input beside "Apply this route" (decided on 2026-12-23). Translation, text to speech, the voice changer, chat reading and Talk AI start only from their own switches. The workflow limits where their results may go.

Turning the row's switch off is [Stop all](#stop-all), with the same question.

The default workflow follows the settings also after it was applied (`Core::delivery_inputs`). A message takes the language preset, the languages and the translator that the settings have when it is accepted. Only the routes stay as they were: turning a route off in the settings counts at once, and one that was off when the workflow was applied stays off until it is applied again. A saved workflow keeps its own languages. When the user gives one of its presets another translator in the settings, [the translations with that preset stop](cross-cutting.md#accepting-and-outputting-messages). When the core itself puts local translation in the place of a translator that it cannot use, the workflow goes on with local translation.

The applied workflow is not remembered. After a launch, the default workflow is applied, and the window opens the workflow that was open last.

## What the graph shows while it runs

- The rows of the list, the cards, the details of a node and the name above the canvas use the same marks (decided on 2026-12-23). The shape tells the state, and the color repeats it:

  | Mark | State |
  |---|---|
  | A pale ring | Off, or stopped with nothing to put right |
  | An orange ring | A workflow that is on and has nothing running |
  | A turning arc | On its way to run |
  | A green ring with a dot | Running |
  | An orange ring with "!" | Held back for a reason that can be put right |
  | A red ring with "×" | Could not start, or its state is not known |

- Under its name, the row of the workflow that is on has a small icon for each input and output it uses: the icon of its card, in color while it runs and gray while it does not (decided on 2026-12-23). The inputs come first: the microphone, listening, chat reading and Talk AI. The outputs follow: the VRChat chat, text to speech, the voice changer, the captions and the files. A microphone that runs shows here even when no node of the workflow accounts for it. The panel inside VR has the same rows.
- A few words follow the icons only for what needs the user: a part failed, safe mode holds a part back, another version runs, or the state is not known. An icon that failed is red. A row that is off has words only when its file cannot be read, when it is read-only or when its state is not known. The words go before the icons where there is little room, and "+2" stands for two icons that did not fit.
- "Running a different version" shows when the workflow on the screen is not the one that was turned on, for example after an edit or after a route was turned on in the settings. The default workflow runs with its chatbox off, because the chatbox needs [consent](#consent), and that alone does not count as a different version. Neither does another language preset, language or translator in the settings, because the default workflow follows them while it runs (both decided on 2026-12-24). A saved workflow keeps its own languages until it is applied again, so a change to them does count.
- The microphone and listening nodes show the level. While the applied workflow has unsaved edits, the mark stays on the nodes that the edits do not change, and the flow along the wires stops.
- Recording that this workflow did not start is shown as "Recording outside this node".
- A feature that safe mode holds back says so on its node.
- A node that is on and does nothing while its workflow is on says why on its card (decided on 2026-12-24), because its feature has a switch of its own in the control panel, and the settings decide whether captions show and whether anything is sent. The words are short, such as "Off in the panel", and lead to the control panel, the setting or the page where that is changed. The tooltip and the details of the node have the whole sentence, and the details have a button that leads to the same place. What the user turned off is gray, and what is missing, such as a model, is orange. A node that waits for the user, such as typed text, gives no reason, and neither does a workflow that is off.
- An output node that runs says on its card who gets it: the VRChat chatbox, the voice in VRChat, your captions, your speakers or a file. No panel or bar sums the destinations up (decided on 2026-12-23).
- When the state is unknown, the screen says that others may hear the user. It never shows an unknown state as stopped.
- The bottom bar of the main window has the same clickable icons for the workflow's inputs and outputs as the [control panel](#the-control-panel) (`native/ui/src/node_graph/lights.rs`, decided on 2026-12-25). A press turns that feature, sending to VRChat (only after consent) or the caption overlay on or off, or opens "Saving to files". When something it needs is missing or a press is refused, the reason and a link to where it is set up show in or above the bottom bar. Where the bar has no room for every icon, what failed, is changing or runs stays in the bar and a "+N" button opens the rest above it.

## Stop all

"Stop all" is in the bottom bar, the control panel and the tray menu, and can have a hotkey (`stop_all`, unassigned at first). The bottom bar remains available over graph dialogs. Models, Hotkeys, Resources and Settings have no bottom bar.

It requires a confirmation before stopping anything (decided on 2026-12-23), because it also ends recordings to files. Instead of opening a confirmation dialog, both the desktop (bottom bar and control panel) and VR (the wrist launcher's "Stop all" button and running workflow rows on the VR panel) swap the pressed control in place into a danger-colored confirmation button for 5 seconds (decided on 2026-12-25). The armed button shows remaining time with a shrinking bar (no numeric countdown) and ignores a second press during the first 0.4 seconds to prevent accidental double-click confirmation. Pressing again within 5 seconds executes the stop; letting 5 seconds pass or pressing Escape (on desktop) restores the original button. The bottom bar, the switch of a running workflow, the control panel, the tray menu, the hotkey and the VR wrist launcher all enter this inline confirmation state. Until the user confirms it, everything keeps running. The hotkey and the tray menu bring the main window to the front to arm the button, or the control panel if confirmation is already armed there. The main window holds one confirmation at a time: this one takes the place of the question about [unsaved edits](#editing-and-saving), and the edits stay as they are. When the user quits or restarts the app instead, that inline confirmation takes the place of this one.

It stops the routes, the recordings to files, the translation, the downloads of models and runtimes, and the speech servers ASTAROT started. No other control ends a recording on its own (decided on 2026-12-23). It disconnects from external servers and leaves them running. The settings of the nodes do not change.

The stop also closes the link to VRChat (OSC). The link opens again for the next message that is to go to the chatbox, for a microphone that starts with mute sync on, and when a workflow that sends to VRChat starts. Typing in the input box opens nothing: the typing indicator does not show until then, and that is not an error. What was accepted before the stop is not sent and does not open the link.

The result has one line for each of the five parts: routes, downloads, speech servers, translation and connections (`StopReport`). Each is stopped, still running or unconfirmed. ASTAROT reports the stop as done only when all five are stopped (CT-26 in [Contracts](contracts.md)).

After a confirmed stop, one line right under the tools of the graph says that everything is stopped and that the nodes are still on or off as they were (decided on 2026-12-24). It takes its place from the canvas, and the cards keep theirs in the window. "Restore before stop" at its right end turns the features that were on back on:

- If the routes or the settings have changed since, the line says so, and a link to the control panel takes its place.
- Talk AI stays off, and so does every feature whose output reaches a node that needs consent. The microphone stays off when it sends to the chatbox.
- Typed messages are not sent again.
- To record to files again, the user confirms the folder again.
- The whole restore has 10 seconds. Features that have not started by then are reported as failed.

"Stop speech" and "Mute ASTAROT's audio output" are narrower. They are in [Stop and mute](cross-cutting.md#stop-and-mute).

## Plugins

A plugin node runs a program that the user registered on this PC. The protocol, the limits and how the program is kept are in [Final text plugins](external-interfaces.md#final-text-plugins). On the screen:

- Registering, listing, inspecting status, updating and removing plugins live on the Plugins page in Settings (`PageId::Plugins`). The plugin node's panel chooses a registered plugin node, shows its status, renders declarative controls for any non-secret parameters the node declares (string, integer, float, boolean and select, editable per workflow without re-permission, with a reset to defaults) and links to that Settings page. Registered plugins also appear directly in "Add a node" with ADR-028-style names (such as "Text transform (plugin name)"), placing a node already bound to that plugin and starting off.
- "Choose package (.astarot-plugin)", "Choose folder", dragging and dropping a `.astarot-plugin` file or plugin folder onto the Plugins page, "Register" (for the example), "Update (.astarot-plugin)" and "Update from folder" ask "Allow this plugin?" before they copy anything. The dialog shows the program's ID, version, license, file name, executable SHA-256 (and package archive SHA-256 when loaded from `.astarot-plugin`), the list of every node name, functional type and declared setting count, and any bundled data files listed in `plugin.json`, and has a check for each of four points: the plugin receives only final text and the non-secret settings it declares (never app settings or API keys); it runs with the user's permissions and can reach files and the network; text it receives might be seen in VRChat if it is used on both sides; and the user is asked only once. For protocol 3, the dialog also lists declared actions, marks those available in VR and requires a separate check for each declared capability (`resident`, `input`, `event`, `actions`, `network`). Dropping or picking an updated package with an already registered plugin ID opens the same dialog with an update re-consent notice. It warns that ASTAROT cannot stop a malicious plugin. Selecting the cancel button copies nothing and changes nothing.
- Registering does not run the program. "Update" replaces the copy and "Remove" deletes it on the Plugins page in Settings; "Use" on a plugin node's panel assigns a registered node to that workflow node.
- The permission belongs to the registered copy. Adding the plugin to another node or workflow, and changing its wires or its destination, does not ask again. An update of the program does. After it, the nodes of the open workflow that were on stay on, and a node whose connections do not allow the plugin goes off and the app says why. Other saved workflows still name the previous copy, so their nodes for that plugin are off the next time they are read. "Use" at the node chooses the new copy, and nothing is asked.
- A copy registered in 0.10.0-beta.2 has no such permission, because that version asked for each node. The app asks once for the copy, at "Use" or at the node's switch.
- A plugin node takes one input and may run as an output-only sink (`text.sink`) or connect to captions, translation, speech synthesis, SRT, TXT, translated SRT, a confirmed chatbox, or another plugin (up to 4 stages in series with a 6-second cumulative timeout, shown alongside the unmeasured external plugin slot on the Resources screen). If the connections do not allow the plugin, turning the node on shows what to change. If the registered copy is gone or was changed, the app says to remove it and register the program again.
- A plugin can be used both where it receives speech from others or text from the screen and where it sends to VRChat (through Chatbox or through speech synthesis connected to the virtual microphone). Such a plugin could carry that text to VRChat. When an edit puts one program on both sides of a workflow, a warning with "Undo" says so. The edit stands, and the cards and the panels of those nodes keep the warning for as long as it is the case. The warning does not look at other workflows. The check at registration covers those too. Each node has its own working folder, and what a node receives from others or the screen is apart from what the user says or types there. This keeps text from mixing by accident. It does not stop a malicious plugin, and the warning says so.
- After a failure the plugin stays stopped, and its panel says how to run it again: apply the workflow. The command is available for this even when nothing in the workflow has changed. The log names the node, the plugin and the reason.
- A running plugin keeps the wires of the saved workflow while the user edits. After a save that changes its wires or its destination, it stops until the workflow is applied again.
- With `protocol: 3` ([ADR-034](../adr/adr-034-resident-plugins-inputs-events-and-actions.md)), resident plugins may also provide active receiver-side text input nodes (`text.input`, connectable only to local non-public outputs such as captions, file logs and non-public sinks), `Event` source and receiver nodes (`event.source`, `event.sink`) and parameterless safe UI actions. Active resident plugin actions appear in the Control Panel and System Tray, while the VR overlay menu exposes only actions marked `vr_menu: true` together with plugin fault and status notifications in VR Notices (Issue #2793); registration, consent, update and removal stay desktop-only.

## What is remembered

| What | Where | Shared by export |
|---|---|---|
| Nodes, wires, names, positions, widths, consent for Talk AI, Avatar Link and the chatbox | `<id>.astarot-graph.json` | Yes, apart from the consent and what belongs to this PC, such as the devices ([The file of an export](data-and-persistence.md#the-file-of-an-export)). Also the languages and engines of all three presets |
| Order of the list | `workflow-order.json`, and `workflow-reserved.json` for deleted IDs | No |
| Workflow opened last, zoom and position of each workflow, wheel behavior, flow animation, whether the wiring hint has appeared | `graph-view-state.json` in the state folder | No |
| Whether the sidebar is collapsed and the setup card closed | `config.json` | No |
| Registered plugins and permissions | `plugins/registry.json`, and `allowed` in the folder of each copy | No |

When `graph-view-state.json` cannot be read, the view starts from the defaults. Nothing that runs depends on it.

## Editing without the app

The developer tool `astarot-graph` edits saved workflows while ASTAROT is not running. The packages do not contain it. Its commands are in [Editing delivery plans offline](../development.md#editing-delivery-plans-offline).

---

# ワークフロー：経路グラフの画面と操作（日本語版）

0.10.0からのメインウィンドウの参照先。経路グラフ、ワークフローの一覧、それぞれの操作で何が起きるかを書く。ほかのページは画面を説明し直さず、ここへリンクする。見た目は`DESIGN.md`、ファイルと設定キーは[データ形式と保存](data-and-persistence.md#ワークフローの設定と同意)、メッセージの受け付けと配信は[横断的な振る舞い](cross-cutting.md#メッセージの受付と出力)、利用者向けの手順は[マニュアル](../../site/ja/features/io-flow.md)にある。

画面は`native/ui/src/node_graph.rs`の`NodeGraphView`と`native/ui/src/node_graph/`のファイルにある。ノードと線の決まりは`native/core/src/controller/messages/plan/free_graph.rs`、開始、停止、並び順、削除は同じフォルダーの`plan/workflow.rs`にある。UIは中核のこれらの関数を直接呼ぶ。そのため、このページの操作の多くは[IPCエンドポイント一覧](reference/ipc-endpoints.md)にない。

## 用語

| 用語 | 意味 |
|---|---|
| ワークフロー | 入力ごとの行き先を決めるノードと線の組。名前を付けて`<id>.astarot-graph.json`に保存する |
| 既定のワークフロー | 一覧の先頭にある組み込みのワークフロー。今の設定から作る。直接は編集できない。起動のたびにこれを適用する |
| ノード | キャンバスの上の1つの入力、処理、出力 |
| 線 | 出力ポートから同じ型の入力ポートへの接続 |
| 開いている | キャンバスに表示している。開いても、動いているものは変わらない |
| 適用中 | 経路を決めているワークフロー。同時に1つだけである |
| 動作中 | 適用したあと、まだ停止していない。または入力か出力が1つ以上動いている。行のスイッチはオンになる |
| 未保存 | 開いているワークフローに、ファイルへ書いていない編集がある。一度も保存していないワークフローも含む。未保存になるのは開いているものだけである |

コードでは、ワークフローを`plan`や`project`とも呼ぶ。

## メインウィンドウ

メインウィンドウは経路グラフで開く。左にサイドバー、下にボトムバーがある。

| 場所 | すること |
|---|---|
| サイドバーの一覧 | ワークフローを選ぶ、始める、探す、並べ替える（[ワークフローの一覧](#ワークフローの一覧)）。検索は最上段の右端に置く。見出しを押すと一覧を折り畳む。右端の矢印がそれを示し、その隣に「+」が出る（2026-12-24の決定） |
| サイドバーの準備カード | 初回設定の進み具合を、ページのボタンの上に示す。閉じると出なくなる。アプリの起動時は畳んだ状態で、手順の数に分かれた丸いアイコン、進み具合の棒、使える機能の数（「0/4」など）、矢印だけを出す。何の進み具合かと次の手順は、ツールチップで示す。この行を押すか、矢印の上でEnterかスペースを押すと開く。開くと、矢印の隣に「初回設定を閉じる」のアイコンが、行の下に次の手順の設定への近道と「設定状況を見る」が出る（2026-12-23の決定）。畳んだサイドバーでは丸い印になり、押すと設定状況を開く |
| サイドバーのページのボタン | 区切り線の上に「ログ」（[ユースケース](use-cases.md)のUC-27）、下に「モデル」「ホットキー」「リソース」「設定」を置く。サイドバーを広げているときはアイコンの横に名前を出し、畳んだときはアイコンだけにする。アイコンの位置は変わらない（2026-12-23の決定）。畳んだサイドバーでは、ワークフローを1つのアイコンにまとめる。印がオンのワークフローの状態を、ツールチップが名前と状態を示し、押すと一覧のページが開く。広げたサイドバーでは、同じ所に見出しの「ワークフロー」を出し、アイコンは付けない（2026-12-24の決定） |
| キャンバスの上のコマンド | 左上に、開いているワークフローを1つの群にまとめる（2026-12-23の決定）。状態の印、名前（未保存の編集がある間は点が付く）、アイコンの「ワークフローを保存」と「この経路を適用」、名前の変更・複製・変更の破棄を選ぶメニューが並ぶ。2つのアイコンは位置を変えない。次にすることに強調色を付け、いまできることがないものは薄くして、理由をツールチップに出す。名前のツールチップには、名前の全体と状態の言葉を出す。群の幅はどのワークフローでも同じで、後ろに並ぶものは動かない。続いて、独立したボタンの「ノードを追加」と、1つの群にまとめた元に戻す、やり直す、検索が並ぶ（2026-12-23の決定）。狭いウィンドウでは名前を縮め、「ノードを追加」をアイコンだけにし、それでも足りなければ2行にする。2行にする高さもないウィンドウでは1行だけを見せ、残りはスクロールで出す。右端に[ワークフローの言語プリセット](#ワークフローの言語プリセット)がある |
| キャンバスの左下のコマンド（2026-12-23の決定） | 拡大と縮小、そのあいだの倍率（押すと100%に戻る）、すべてのノードを表示、選んだノードを中央に表示、ホイールの働きと流れの表示を選ぶメニュー |
| ボトムバー | 低い1行の帯。アプリ全体に関わるものを右に並べる。[通知と警告](#通知と警告)、[いま生きている入出力](#いま生きている入出力)のアイコン、これまでの通知を出すベル、ASTAROTの音声出力のミュート、右端に「すべて停止」。設定ではミュートを出さない |

「モデル」「ホットキー」「リソース」「設定」は現在の画面に重ねて開く。閉じると元の画面に戻る。「ログ」ではワークフローの行を押すとグラフに戻る。「ログ」で行を開いているときは、Escで先にその行を閉じる。

「モデル」は「高度な設定」と同じモデルカタログを表示する。一覧や取得内容の確認画面を開くだけではダウンロードを開始しない。Escで確認画面を閉じ、もう一度押すと一覧を閉じる。

F6を押すとウィンドウの次の領域へ、Shift+F6を押すと前の領域へ、フォーカスが移る（2026-12-24の決定）。最後の領域の次は最初に戻る。領域の順番と、それぞれでフォーカスが移る先は次のとおり。

- **サイドバー。** いま開いている画面のボタン。グラフのときは一覧の見出し。
- **設定のページの一覧**（設定を開いている間だけ）。いま開いているページ。
- **画面の中身。** グラフではTabが止まるノード、「ログ」と「リソース」では最初のボタン。設定のページでは最後にいた部品で、まだどこにもいなければ最初の部品。

フォーカスを受ける部品がない領域は飛ばす。ボトムバーは最後の領域に含めるので、そこでF6を押すとサイドバーへ移る。ダイアログを開いている間、ホットキーの記録中、日本語入力の変換中は、どちらのキーも働かない。

「リソース」は、使用中のGPUメモリ、全部を動かしたときに使う見込みの量、ノードごとの内訳を表示する。内訳はメモリを使うノードごとに1行で、状態、量、詳細を開くボタンを並べる。オンのワークフローの内訳を出し、オンのものがなければ開いているワークフローの内訳を出す。1つのモデルを共有するノードは1行にまとめる。測定で分けられるのはアプリの部分ごとまでで、ノードごとには分けられないため、内訳の量は見込みである。下にリソース設定とモデルカタログへのリンクを置く。測定とメモリの上限は[横断的な振る舞い](cross-cutting.md#初期化中オフライン能力の不足)にある。

ウィンドウの幅が680px未満か、タイトルバーを除いた高さが396px未満のとき、サイドバーは自動で細くなる。このとき「一覧を畳む」で保存した選択は変わらない。

広げたサイドバーの幅は、右端で変えられる（2026-12-24の決定）。ドラッグするか、右端にフォーカスを置いて左右の矢印、Home、Endを押す。ダブルクリックかShift+下で、元の幅に戻る。幅は表示100%での値で保存し、表示の大きさに合わせて広がる。最も狭い幅は、見出しと準備カードが収まる幅である（`list_width.rs`の`LEAST`）。最も広い幅は、ウィンドウの半分か`MOST`の小さいほうである。

表示を大きくして、ワークフローの名前の入る幅が100%のときより足りなくなると、サイドバーは自動で細くなる（2026-12-24の決定）。100%でも途中で切れる名前は、100%で見える分だけを数える。細いサイドバーでは、ツールチップが名前を示す。「一覧を広げる」を押すと、100%のときの幅を表示の大きさに合わせて広げた幅で開き、それが利用者の決めた幅になる。どちらの場合も「一覧を畳む」で保存した選択は変わらない。

### いま生きている入出力

ボトムバーは、いま生きている入力と出力を1つずつ小さなアイコンで示し、動作中のカードと同じ緑の印を付ける（2026-12-23の決定）。グラフ、「リソース」、設定のどれでも出す。示すのはアプリが測った実際の状態で、開いているワークフローの予定ではない。

| アイコン | 生きているもの |
|---|---|
| 入力 | マイク、相手の声の聞き取り、チャットの読み取り、おしゃべりAI |
| 出力 | VRChatのチャット欄、仮想マイク、自分のスピーカー、字幕、ファイル |

- アイコンと色はノードと同じにする。入力と出力のあいだに線を引く。ツールチップとアクセシブルな名前が、両方を言葉で示す。
- 何も生きていないときと、中核が応答しないときは、何も出さない。
- 声が動いているのに出力を確認できないときは、仮想マイクのアイコンに注意の印を付け、相手に聞こえているかもしれないことを言葉で示す。
- 狭いバーに入りきらないアイコンは、「+2」のように数で示す。

### 通知と警告

通知と警告は、ボトムバーに1行で1つずつ出す（2026-12-23の決定）。中核からの知らせ、保存や適用の結果、編集の結果と「元に戻す」は、どれもここに出る。操作パネルは別のウィンドウなので、開いている間は通知を自分で出す。

- **順番。** 状態不明、停止の途中、停止の未確認を最初に出し、続く間は消さない。次が新しい通知で、新しいものから出す。最後が、続いている状態である。定型文の録音中、停止済み、メモリ不足で字幕のプレビューを出せないこと、マイクの待機がこれにあたる。
- **時間。** 通知は9秒たつか、閉じると消える。続く失敗は、閉じるか直るまで残す。
- **幅。** 長い通知は途中で切り、ツールチップに全文を出す。幅が足りないときと、先に出す状態があるときは、バーのすぐ上に全文を出す。ベルの一覧を開いている間、バーの上に出すのは一覧だけで、状態はバーの中に収まるように切って出す。
- **ベル。** これまでの通知を新しい順に出す。それぞれに種類、本文、何分前かを付ける。直前の停止の結果は先頭に置く。検索と消去ができる。残すのは32件までで、アプリを終えると消える。中核からの知らせをまだ開いていない間は、ベルに点を付ける。

## ワークフローの一覧

既定のワークフローは行を削除するまで先頭にある。その下に、保存したワークフローを利用者が決めた順で並べる。開いているワークフローに保存先のファイルがない間は、それを最後に出す。

- **行。** 状態の印、名前、スイッチを置く。オンのワークフローだけは、名前の下に[入力と出力のアイコン](#動作中の表示)を並べる（2026-12-23の決定）。行に地の色は付けない。開いているワークフローの行だけは、印からスイッチまでをテーマの色の地に載せる（2026-12-23の決定）。ポインターの下の行には、控えめな地が付く。キーボードで行へ移ると行のまわりに枠が付き、地の色は変わらない。押しただけでは枠は付かない。行と行の隙間を押しても、名前を押したことになる。スイッチは、表示100%までは設定のスイッチより小さく描き、125%で同じ大きさになる。押せる範囲は設定のスイッチより狭くしない。一覧の見出しの文字は名前と同じ大きさで、太さで見分ける。見出しの言葉は、表示の大きさによらず「ワークフロー」とし（2026-12-24の決定）、文字は印と同じ位置から始める。見出しは選択中の行ではないので、ほかの行と同じく地の色を付けず、ポインターが上にある間だけ控えめな地を付ける（2026-12-24の決定）。名前を押すと開く。スイッチは開始と停止である。[印](#動作中の表示)が状態を示す。未保存の変更がある間は、名前の後ろに点を付ける。ツールチップと読み上げでは、ノードの数、動作中の数、マイクの状態、入力と出力の名前を言葉で伝える。
- **行の操作。** 右クリックかShift+F10で「名前を変更」「複製」「ファイルに書き出す」「ワークフローを削除」を開く。既定のワークフローでは「名前を変更」以外を選べる。一度も保存していないワークフローで選べるのは「名前を変更」と「複製」だけである。保存せずに離れると消える。
- **並べ替え。** 行をドラッグするか、「並べ替え」を選んで矢印キー、Enter、Escで動かす。動かせるのは保存したワークフローだけである。
- **検索。** 虫眼鏡を押すと左へ広がって入力欄になり、開いている間は虫眼鏡がその右端になる。虫眼鏡の位置と、下の表示は動かない。一覧には、入力した語をすべて名前に含むワークフローだけを出す。大文字と小文字、全角と半角は区別しない。1つもないときは、その旨を1行で出す。欄でEscを押すか、もう一度虫眼鏡を押すと欄を閉じ、すべての行に戻る。絞り込んでいる間に動かした行は、隠れた行を越えて、置いた場所の前後の行の隣に入る。
- **見出し。** 見出しのどこを押しても一覧を見出しの下に畳み、もう一度押すと開く（2026-12-24の決定）。ほかの画面へは移らない。右端の矢印が次の動きを示し、キーボードのフォーカスを受ける。「+」は矢印の左に、ポインターが見出しの上にある間か、フォーカスが見出しの2つのボタンのどちらかにある間だけ出す（2026-12-24の決定）。場所は空けておくので、ほかのものは動かない。見出しを右クリックするか、ボタンの上でShift+F10を押すと、一覧の操作のメニューが開く（2026-12-24の決定）。中身は「名前の順に並べ替える」「新しい順に並べ替える」「ワークフローを新規作成」「ファイルから取り込む」である。並べ替えは、保存したワークフローの順番を1回だけ変える。「元の並びに戻す」は、その順番がまた変わるか、アプリを終了するまで選べる。保存したワークフローが2つに満たなければ並べ替えるものがないので、あとの2つだけを出す。畳んだサイドバーでは、ワークフローのアイコンに同じメニューがあり、その下の「+」は常に表示する。一覧の下の警告は畳んでも残る。畳むと検索は終わり、検索か「+」を押すと一覧が開く。アプリの起動時は必ず開いている。畳んだサイドバーから開く一覧のページには、ここでの検索や折り畳みに関係なく、すべてのワークフローを出す。
- **削除。** 保存したワークフローのうち、開いているもの、適用中のもの、未保存の変更があるもの、読めないもの、この版が知らないノードを含むものは削除しない。「直前の削除を取り消す」は、次に削除するかアプリを終了するまで使える。削除したワークフローの番号は、ほかのワークフローに使わない。
- **既定のワークフローの削除。** 停止中なら、グラフを開いたままでも行を削除できる。確認と取り消しの操作は同じである。グラフを開いていた場合は、保存した先頭のワークフローを開く。実行はしない。保存したものがなければ、キャンバスには設定から作った経路を引き続き表示する。再起動や更新でも行は一覧に戻らない。起動時の経路とテンプレートは変わらない。コントロールパネルとVRパネルでは、停止できるように動作中の経路を表示する。
- **読めないファイル。** ファイルを読めないワークフローの行は出ない。一覧の下の警告に番号を出し、ファイルは上書きしない。コントロールパネルとVRのパネルでは、オンになっている間だけ行を残し、そこからオフにできる。
- **未対応のノード。** この版が知らないノードを含むワークフローは読み取り専用で開き、ファイルを変えない。

ダイアログを開いている間、行のスイッチは押せない。

### 書き出しと取り込み

どちらもメインウィンドウのダイアログで行う（`node_graph/share.rs`）。ファイルに入る内容は[記録するもの](#記録するもの)に書いてある。

- **書き出し**は、行の操作と、開いているワークフローの名前の横のメニューにある。書き出すのは保存済みの版で、未保存の変更があるときはダイアログにそのことを出す。ダイアログには、ノードがファイルに入ることと、ファイルに含めないものを書く。利用者がノードに付けた名前と、プリセットの言語とエンジンも並べる。「保存先を確認」を押すと、入力したパスのフォルダーを調べて表示する。そのあとの「書き出す」で初めてファイルを書く。
- **取り込み**は、一覧の操作のメニューにある。ファイルのパスを受け取り、その中のワークフローを新しいワークフローとして保存する。開始はしない。VRChatへの送信は、利用者がもう一度同意するまでオフである。取り込んだワークフローはグラフで開く。未保存の変更が失われるときは開かず、一覧に加えるだけにする。

## コントロールパネル

コントロールパネルは、オンのワークフローに合わせて中身が変わる（2026-12-24の決定）。動作中のワークフローを出し、なければ適用中のものを出す。行を削除していなければ初めは既定のワークフローである（`native/ui/src/panel/workflows.rs`）。

すぐに済む操作だけを置く（2026-12-24の決定）。1回押すだけで済まないものは、設定かノードで決める。

- **上の操作。** 「ミュート」は、メインウィンドウの下部バーと同じく、「すべて停止」の横のアイコンである。読み上げだけを止めるボタンはここにはない。トレイのメニュー、ホットキー、設定のウィンドウにあり、ここでテキスト読み上げをオフにしても止まる。
- **ワークフロー。** 行には、名前、グラフで開くボタン、スイッチを置く。スイッチをオンにすると適用し、オフにすると「すべて停止」と同じ確認を出す。
- **入力と出力。** 行の下に、[下部バー](#動作中の表示)と同じ絵柄のアイコンを1行に並べる（`native/ui/src/panel/strip.rs`）。マイク入力、聞き取り、チャット読み取り（OCR）、次に翻訳、次にVRChatチャット送信、テキスト読み上げ（TTS）、ボイスチェンジャー（RVC）、字幕オーバーレイ、ファイルの順である。アイコンは状態を表し、押すとその1つがオンかオフになる。淡い地に色の付いたアイコンはオンで、動いている間は緑の印が付く。灰色はオフである。回る印は切り替えの途中、赤い印は失敗、薄いアイコンは足りないものがあることを表す。名前と状態の言葉はツールチップに出し、スクリーンリーダーも読み上げる。保存したワークフローでは、オンのノードが使うものだけを出す。既定のワークフローは設定そのものなので、すべて出す。1行に入らないときは次の行に続ける。
- **オンにならないとき。** 薄いアイコンを押すと、足りないものをアイコンの下に出し、用意する場所へのリンクを添える。断られた開始の理由も同じ場所に出す。どのアイコンのことでもない理由は、アイコンの上に出す。
- **VRChatへの送信。** アイコンで`SEND_MESSAGE_TO_VRC`をオンにできるのは、利用者が設定で一度オンにしたことがあり（`SEND_MESSAGE_TO_VRC_CONFIRMED`）、ワークフローのノードの同意も済んでいるときだけである。それまでは何も送らず、アイコンの下の行から設定かグラフへ移れるようにする。パネルでは同意を受け付けない。
- **ファイル。** アイコンは、ワークフローにファイル出力があるとき、ファイルに保存しているとき、保存したファイルについて伝えることがあるときに出す。これはスイッチではない。押すと、メインウィンドウに「ファイルへの保存」を開く（`native/ui/src/node_graph/save_files.rs`）。そこに、フォルダー、「保存先を確認」、「選んだ出力の保存を開始」、警告がある。保存を終えるのは「すべて停止」だけである。
- **ワークフローの外。** ワークフローのどのノードも使わないのにオンの機能も、アイコンを出す。ここからいつでもオフにできる。ホットキーで頼んで始まらなかった機能も、理由と一緒に出す。
- **ほかのワークフロー**を開くと、残りのワークフローの行が並ぶ。動いているものがある行の小さなアイコンは、状態を見せるだけである。

パネルではワークフローを保存しない。言語、機器、モデルの設定も置かない。保存したワークフローは自分の言語を持ち、グラフで変える。既定のワークフローと、新しいワークフローの初めの言語と翻訳エンジンは、「翻訳」のページの一番上の「既定のワークフローの言語」で変える。定型文、メッセージの入力欄、おしゃべりAIの帯は、ワークフローによって変わらない。

## ワークフローの作成

適用したワークフローで有効なホットキーは保存済みのショートカットの後に登録する。キーを押してから処理を始めるまでに配信の世代が変わった場合はその操作を破棄する。

音量トリガには音声認識中のマイクかスピーカーの実効値を使う。しきい値は32768を基準とするdBFSで指定する。ミュート中の音や音量計だけを動かしたときの音は使わない。

自動で動くトリガから画面の取り込みは始められない。

サイドバーの「+」でテンプレート（`free_graph.rs`の`WorkflowTemplate`）を選ぶ。空のワークフローも選べる。名前の欄には、テンプレートの名前が初めから入っている。ほかのワークフローが同じ名前を使っていれば、「字幕だけ 2」のように番号が付く。名前は変えられる。「作成」を押すと作られる。名前は64文字以内で、制御文字と、ほかのワークフローと同じ名前は使えない。名前を変えるときの決まりも同じである（`workflow_name.rs`）。

- 同梱テンプレートのノードはすべてオンである。作成しただけではワークフローは動き出さない。
- 機器は代わりに選ばず、同意も済ませない。
- 新しいワークフローは未保存の状態で開く。

「字幕だけ」を適用すると初期設定では音声認識とマイクと字幕の準備を案内する。翻訳ノードはオンのままだが、音声認識から字幕表示へ直接つながっているため原文の表示に翻訳モデルは要らない。この経路を切ったり「VRC送信」などの出力を追加したりすると通常の案内に戻る。

複製も未保存の状態で開く。ノード、線、幅は引き継ぎ、同意はすべて外す。名前は元の名前に「のコピー」を付けたもので、同じ名前のワークフローがあれば2からの番号を足す。64文字を超えるときは、元の名前の終わりを省く。既定のワークフローは編集できないので、最初の編集でコピーを開き、編集はそのコピーに入れる。キャンバスの上では、ほかのワークフローの「ワークフローを保存」の所に「複製して編集」を出し、メニューは出さない。開いているワークフローに未保存の編集があるときは、作成や複製の前に[確認する](#編集と保存)。

## キャンバスでの編集

### ノードのカード

カードの構成は、どの種類のノードでも同じである（2026-12-23と2026-12-24の決定）。描くのは`segal_cpui::node_card`である。

- **見出し。** 暗い帯に、左からノードの種類のアイコンと名前を、右端にスイッチを置く。
- **アイコン。** アイコンとその色は、ノードが何をするかを表す。同じことをするノードは、エンジンやランタイムが違っても同じアイコンと色にし、違いは名前で表す（2026-12-24の決定）。役割ごとのアイコンは、`native/ui/src/node_graph/catalog.rs`の`kind_glyph`が決める。「ノードを追加」、ノードの詳細、ワークフローの行、下部バー、VRのパネル、設定のメニュー、ログのどこでも、同じ役割には同じアイコンを使う。
- **ポート。** 見出しの下で、入力を左の縁に、出力を右の縁に並べる。ポートは同じ直径の円で描く。複数の線を受け取れる入力だけ中央の点に輪を付ける。単一入力と出力は塗り丸にする。色はデータの型を表す。ポインターを重ねると円が大きくなる。ドラッグで吸着した接続先とキーボードで選んだ接続先には外側に光を付ける。ドラッグ中および`C`キー配線中は、追加接続か既存線の置換かを予告し、置換される既存の線は点線で示す。同じポートへ収束する複数の線は曲率を散らして描き、1本だけを選んで消せる。
- 「接続中の入力」が空のときは、初めて欄が見えたときだけ配線の方法を案内する。空の欄を離れるまで表示し、別のワークフローでも繰り返さない。
- **下端。** 左に状態の印を置く。言葉を添えるのは、伝えることがあるときだけである。足りないものや止めている理由、失敗、開始の準備中、ノード外での収音、動いている出力が誰に届くかがこれにあたる。何もないカードには言葉を出さず、選んである内容も書かない。矢印の付いた言葉はボタンで、押すとそこに書いてあることを変えられる場所へ移る。ツールチップと読み上げでは、どのカードの状態と選んである内容も言葉で伝える。
- **設定。** 右下の矢印で、ポートと下端の間に開く。1項目を1行で出し、変えられるものは欄に、モデルのように表示だけのものは値にする。「v」で開き、「^」で閉じる。カードが伸びても、矢印はいつも右下にある。開閉すると同じ場所に別の操作が来るので、0.5秒以内（`SECOND_PRESS`）に同じ場所をもう一度押しても何も起きない。出すもののないノードに矢印はない。

カードは初め閉じている。閉じたカードの高さは、ポートの数だけで決まる。

### ポインターでの操作

| 操作 | 結果 |
|---|---|
| カードを押す | ノードを選び、[詳細](#ノードの詳細)を開く |
| カードの名前を押す | その場で名前を変える |
| カードの名前をドラッグする | カードを動かす。操作のないほかの部分をドラッグしても動く。動かせるカードの名前の上では、ポインターが手の形になる |
| カードのスイッチを押す | 開いているワークフローのノードをオンかオフにする |
| カードの右下の矢印を押す | ノードの設定をカードの中に出す、しまう |
| カードの中の設定の下にある「すべての設定」を押す | ノードの[詳細](#ノードの詳細)を開く |
| カードの右端をドラッグする | 幅を変える |
| ポートから別のポートへドラッグする | つなぐ。線は、つなげるポートに吸い付く |
| 配線のドラッグ中にEscを押す | 予告を消す。その後でボタンを離しても、線はつながらず「ノードを追加」も開かない |
| ポートからドラッグして何もない所で離す | そのポートに合う種類だけを並べた「ノードを追加」を開く |
| 何もない所を続けて2回押す | その位置で「ノードを追加」を開く |
| 「ノードを追加」で種類を選ぶ | 続けて、置く位置を押す。待っている間は、そのことをキャンバスの下端に出す（2026-12-24の決定）。そこの「中止」かEscでやめる。置いたノードは選んだ状態になる。詳細は、開いていなければ閉じたままにする |
| Shiftを押しながら何もない所をドラッグする | 複数のノードを選ぶ。まとめて揃えたり、複製したり、削除したりできる |
| 線を押し、×かDeleteを押す | 線を外す |
| 何もない所をドラッグする、中ボタンでドラッグする | 表示する位置を動かす |
| ホイール | 拡大と縮小。利用者が切り替えていれば表示する位置を動かす。Ctrlを押しながらのホイールとピンチは、いつも拡大と縮小である |

手で変えられる倍率は22%から180%まで（`ZOOM_MIN`と`ZOOM_MAX`）。

「すべてのノードを表示」は、必ずグラフ全体を見せる（2026-12-24の決定）。左下のコマンドと開いたパネルを避けた範囲に、開いた設定も含めてすべてのカードを収め、その範囲の4分の1を余白に残す。22%で収まらないグラフでは、まず余白を減らし、それでも足りなければ全体が見えるまで22%より小さくする。そこからは拡大だけができる。5%より小さい倍率ではカードをそれ以上小さくせず、間隔だけを詰める。初めて開いたワークフローもこの表示で始まり、倍率も含めて保存する。

ウィンドウの幅が620px以下のとき、ノードは送信、受信、ファイル出力の3つに分かれて縦1列に並ぶ。それぞれの中では、既定のワークフローとその複製にある組み込みのノードが流れの順に並び、テンプレートのノードと追加したノードがそのあとにIDの順で並ぶ（`FreeGraph::logical_order`）。左下のコマンドは出ない。

### キーボードでの操作

| キー | 結果 |
|---|---|
| 矢印キー | `FreeGraph::logical_order`の順にノードのフォーカスを移す |
| Enter、Space | ノードの詳細を開く |
| Shift+左、Shift+右 | カードの幅を変える。Shift+下で既定の幅に戻す |
| C | そのノードから線をつなぎ始める。矢印キーかTabでポートを選び、EnterかSpaceでつなぎ、Escでやめる |
| Delete、Backspace | フォーカスのあるノード、選んだ線、まとめて選んだノードを消す |
| / | 検索を開く |
| +、-、0、. | 拡大、縮小、すべてのノードを表示、選んだノードを中央に表示 |
| Ctrl+Z、Ctrl+Shift+Z | 元に戻す、やり直す |

縦1列の表示では、幅を変えるキー、C、表示を変えるキーは働かない。Escは1つずつ閉じる。ダイアログ、開いているメニューや一覧、配置・改名・接続の途中の操作、詳細の順である。選択は残る。

### ノードの詳細

詳細はグラフの右に出る。ウィンドウの幅が960px未満のときは下に出る。見出しにノードのスイッチと閉じるボタンがある。その下は、上から次の順に並ぶ。

- 状態：動いているか、止まっているノードを動かすのに要ること、または動かせない理由と、使う見込みのメモリ。別のページで直せることには、そこへのリンクを付ける。安全モードで止まったノードなら「リソース」へ移る。
- 「モデル」：speech.cppで動くノードで、使うモデルを選ぶ一覧。下で説明する。
- 「主な設定」：カードの中の欄と同じ項目。設定のある種類にだけ出る。翻訳のノードの言語プリセット（1〜3）はここで選ぶ。
- 「経路と動作」：出力先と、経路を使うか。翻訳のノードでは、翻訳するかも選ぶ。
- 「ファイル出力」：その入力をどのファイルに保存するか。
- 「配置と共通設定」：位置と、モデルカタログ、その機能の設定ページへのリンク。

経路のスイッチと「ファイル出力」が出るのは、既定のワークフローとその複製にある組み込みの入力、認識、翻訳のノードだけである。テンプレートのノードと追加したノードには出ない。

足元のボタンで、ノードの複製と削除、キーボードでの接続（Cキーと同じ）ができる。UIの大きさが100%で高さが440px以上の詳細では、状態とこのボタンの位置を変えず、間だけをスクロールする。それより低い詳細では、見出しの下をすべてスクロールする。

使う見込みのメモリは「リソース」と同じもので（`Core::resource_outlook`）、詳細を開いているあいだ5秒ごとに読み直す。計測がないときは、選んだモデルのカードの値か「未計測」を出す。

#### モデルを選ぶ

一覧は1つのモデルを1行で示し、ライセンス、ダウンロードの大きさ、使うメモリ、おすすめかどうかを添える（`native/ui/src/model_downloads/choices.rs`の`ModelDownloads::choices`）。このPCにあるモデルが先で、おすすめのモデルが次に来る。残りは押すと開く。載せるのは各モデルの既定のファイルだけである。ほかのファイルはモデルカタログにあり、一覧の下のボタンで開く。

- このPCにあるモデルの行を押すと、そのモデルを選ぶ。矢印キーでは変わらない。
- モデルは共通設定の1つで、ワークフローには含まれない。選んだモデルはすべてのワークフローに効き、一覧にもそう書く。「聞き取り」の入力だけを聞く認識のノードでは聞き取りのモデルを、ほかの認識のノードではマイクのモデルを変える。
- 「取得」は、ライセンスと大きさを示す[ダウンロードの確認](../internals/model-downloads.md#設定画面からの既定モデル取得日本語版)を開く。そこで同意するまで何も取得しない。
- その設定を使うサーバーが動いているあいだはモデルを選べず、一覧に理由を出す。設定でspeech.cppを外部サーバーにしていて、このモデルを使っていないときも、そう書く。

この一覧があるのはspeech.cppのノードだけである。ほかのノードのモデルと、翻訳のエンジンは設定のページで決め、カードには今の選択を表示する。機器、言語プリセット、声、ピッチ、検索結果の混合率はノードごとの設定である。カードと詳細のどちらで変えても同じ値になる（[データ形式と保存](data-and-persistence.md#ワークフローの設定と同意)）。

### ワークフローの言語プリセット

キャンバスの上の右端にある「ワークフローの言語プリセット」は、ワークフロー全体のプリセット（`Project::tab`）を決める。自分のプリセットを持たない翻訳のノードと、翻訳のノードを通らない入力の音声認識が、この値を使う。

- 押すとメニューが開き、3つのプリセットの言語と翻訳エンジンが並ぶ。ワークフローは作ったときに設定の言語を写す。あとから設定を変えても、ワークフローの言語は変わらない。保存したワークフローと新しいワークフローでは、メニューにもそのことを書く。
- プリセットの下の「いまの言語設定に合わせる」を押すと、3つのプリセットの言語が、いまの設定の言語に変わる（2026-12-23に決定）。選んでいるプリセット、ノードごとのプリセット、翻訳エンジンは変わらない。既定のワークフローは設定に従うので、この項目を出さない。
- すでに同じ言語のときは押せず、その理由を出す。ワークフローが使うプリセットの翻訳エンジンが設定と違うときも、同じように押せない。そのワークフローは適用できないためである。新しい言語に翻訳エンジンが対応していないと、設定のほうがローカル翻訳に変わるので、この状態になる。ワークフローの翻訳エンジンを、ここで代わりに変えることはしない。
- 選ぶとワークフローの編集になる。ほかの編集と同じく元に戻せて、保存して適用すると使われる。今のプリセットを選んでも何も変わらない。既定のワークフローで選ぶとコピーができ、コピーのほうが変わる。メニューにもそのことを書く。
- 自分のプリセットを持つノードは変わらない。そういうノードがあるときは、メニューにもそのことを書く。ノードの詳細の「ワークフローに合わせる」を押すと、この値に戻る。
- ワークフローを編集できない間は押せない。
- ウィンドウが狭いときは、まず名前を省き、次に番号だけにする。ツールチップと読み上げの名前には両方を残す。コマンドの横に番号も入らないときは、次の行に置く。

### 編集と保存

編集した内容は、保存するまでメモリにだけある。64回まで元に戻せる（`MAX_UNDO`）。「保存」はファイルに書く。名前が要る。「変更を破棄」は、確かめたあと保存済みの版に戻す。ワークフローを編集して保存できるのはグラフだけである。

下書きはない。未保存の編集があるワークフローから離れるとき、保存するか、破棄するか、編集に戻るかを聞く（`leave.rs`）。入力途中の名前や設定も編集として数える。離れる操作は次のとおり。

- ワークフローを開く、作成する、複製する。開いていないワークフローの名前を変える。
- 設定を開く。
- アプリを終了する、再起動する。

「編集に戻る」とEscでは何も変わらない。編集と元に戻す履歴は、離れたときに終わる。アプリをトレイに残してウィンドウを閉じるときは聞かず、ワークフローも開いたままである。

保存しても適用はしない。開いているワークフローのファイルが先に変わっていた場合、失う編集がないときだけ、新しい版を読み込む。取り消した編集と、入力中のノードの名前も編集に数える。それ以外は編集を残し、複製するか編集を破棄するまで保存を断る。自動でコピーを作ることはない。

保存に失敗しても編集は残り、次にすることを画面に出す。設定フォルダーへのほかの書き込みは0.5秒まで待ち、それでも終わらなければ、少し待ってから保存し直すよう伝える。空き容量が足りないときは、容量を空けるよう伝える。ほかの理由では、保存先と名前を確かめるよう伝える。

## ノードと線

ASTAROTが読み込める種類は`KNOWN_NODE_KINDS`にあります。「ノードを追加」には`ADDABLE_NODE_KINDS`のうち利用できる種類と登録済みプラグインが並びます。

分類は「入力」「認識と変換」「読み上げ」「出力」「トリガと制御」「拡張」の6つです。ポートは音声・テキスト・イベント・画像を扱います。同じ型のポートが複数あるときは、字幕の原文と訳文のように中身も示します。

左の一覧で絞り込めます。「すべて」は幅に応じて1列か2列で表示し、分類を選ぶと説明付きの1列になります。

文字を入力すると全分類から探します。ポートの型での絞り込みと、線を引いたときの接続条件は保ちます。

「最近使った」には直近で選んだ4種類を表示します。履歴とお気に入りはアプリの終了まで保ち、現在選べるものだけを表示します。

次の決まりに合わない線は`FreeGraph::connect_ports`が断り、画面に理由を出す。

- 両端の型が同じである。
- 同じノードにはつながず、循環も作らない。
- 単一入力ポート（`core.asr.*`、`core.rvc`、`core.talk_ai`、`core.plugin`、音声出力）に入る線は1本で、2本目をつなぐと前の線と入れ替わる。多入力テキストポート（`core.chatbox`、`core.tts.*`、`core.caption`、`core.translate`、`core.glossary`、テキスト系`core.file.*`）には複数の線を追加接続できる。出力ポートからは、翻訳ノード経由と原文直結の両方へ分岐できる（2026-12-25の決定）。
- 相手から受け取ったもの（聞き取りとチャット読み取り）は、VRChatのほかの人に届く出力（チャットボックスと仮想マイク）へ流れない。
- 送信前の確認とワードフィルターを避ける線はつなげない。グラフの形にかかわらず、中核が両方を適用する。
- 既定のワークフローとその複製にあるファイル出力は、決まった入力からだけ受け取る。テンプレートのファイルのノードと利用者が追加したものは、どの入力からも受け取る。

ノードを消すと、その線も消える。前後のノードを自動でつなぐことはない。

### ランタイムごとの種類

音声認識と読み上げのノードは、動かすランタイムごとに種類が分かれる。「ASR（speech.cpp）」「TTS（VOICEVOX）」のように、何で動くかが名前で分かる（2026-12-24の決定、[ADR-028](../adr/adr-028-node-kinds-by-runtime.md)）。種類とエンジンの対応は`native/core/src/controller/messages/plan/runtimes.rs`の`RUNTIMES`にある。「TTS（VOICEVOX）」はASTAROTの中でVOICEVOXを動かし、「TTS（外部のVOICEVOX）」は利用者が起動したVOICEVOXを使う。

- ノードは自分の種類のエンジンで動く。「共通設定」で選んだエンジンには左右されない。モデル、処理デバイス、接続先、APIキーは「共通設定」のそのエンジンの値を使う。適用中のワークフローのエンジンが設定のページの選択と違う間は、そのページで知らせる。
- 「マイク」と「聞き取り」は、別々のエンジンで認識できる。
- 読み上げのノードのエンジンが読むのは日本語である。ほかの言語は、どの種類でもspeech.cppが読む。声を自分で持つエンジンは、ノードの声で読む（次の節）。
- クラウドのサービスと「カスタム」の音声認識はWindowsでだけ動く。Linuxの「ノードを追加」には出ない。Windowsで作ったワークフローにあるときは、カードにそう書き、開始しない。
- クラウドのサービスのノードは、「音声認識（ASR）」のページでAPIキーを保存するまで何も送らない。キーがないときは、カードに「APIキー未設定」と出て開始しない。
- 既定のワークフロー、テンプレートの音声認識、種類を分ける前に保存したワークフローは、「共通設定」のエンジンに従い、ノードの名前もそのエンジンのものになる。ワークフローを保存すると、そのときのエンジンがノードに決まる（[データ形式と保存](data-and-persistence.md#ワークフローの設定と同意)）。

### 読み上げのノードの声

VOICEVOX、COEIROINK、AivisSpeech、SHAREVOXのノードは、そのエンジンの声の1つで読み上げる。声はノードの詳細で選ぶ（`native/ui/src/node_graph/node_settings.rs`の`SettingId::EngineVoice`、2026-12-24の決定）。デバイスやピッチと同じく、声はノードごとの設定である。

- 声を持たないノードは、そのエンジンに最後に選んだ声で読み、その声を表示する。「共通設定に合わせる」を押すと、この状態に戻る。ほかのエンジンの声で読むことはない。どの声も選ばれていなければ、カードに「話者未選択」と出て開始しない。
- 声を使うときの条件は、選択のすぐ下に出す。アプリ内のVOICEVOXではクレジット、利用規約を開くボタン、人物ごとの条件と制限を出し、自分で入れたエンジンではクレジットの案内を出す。カードには置く場所がないので、声の名前だけを出す。
- 自分で入れたエンジンに声の一覧を問い合わせるのは、「再確認」を押したときだけである。アプリ内のVOICEVOXの一覧は、詳細を開いたときにPCにある声のパックから読む。パックか実行環境がなければ、そのことを書き、「テキスト読み上げ（TTS）」のページへ案内する。
- 「テキスト読み上げ（TTS）」のページに並ぶのは、そのページで選んだエンジンの声である。適用中のワークフローのノードが別のエンジンで、声が選ばれていないときは、ページにそう書き、そのノードへ案内する。

### 同意

おしゃべりAI、チャットボックス、アバター連携、プラグイン（`requires_consent_kind`）は、追加したときはオフである。おしゃべりAI、アバター連携、チャットボックスは、初めてオンにするときに「オンにする前の確認」を開く。起きることを並べ、項目ごとにチェックを付けてもらう。「やめておく」を選ぶとオフのままである。プラグインはプログラムを登録するときに聞き（[プラグイン](#プラグイン)）、そのあとノードをオンにするときには聞かない。このノードのカードでは、アイコンに盾の印が付く。確認するまでは琥珀色で、確認したあとはチェックの入った目立たない印になる。

アバター連携（`core.avatar_link`）にはポートがない。実験的機能の[アバターパラメーター](external-interfaces.md)を使う。ノードがないワークフローでは従来の設定に従う。ノードがある場合は確認済みのノードが少なくとも1つオンのときだけ連携する。複数のノードでもOSCの接続は共有する。すべて停止すると送信済みの値を戻してからOSCの接続を閉じる。実験的機能がオンなら、連携を許可するワークフローを適用するとOSCに再接続する。

アバター連携ノードの詳細画面で、ワークフローごとに定型文を編集する。ワークフロー内のアバター連携ノードはすべて、`settings.phrases`に同じ配列を持つか、すべてこの項目を省く。先頭を1番とし、空欄も含めて最大32件とする。共有用のプリセットには定型文を含めない。

おしゃべりAI、アバター連携、チャットボックスの同意はワークフローに保存する。複製したとき、取り込んだとき、同意の文が利用者の見ていない版に変わったときは、もう一度聞く。アバター連携では、メニューからの定型文送信を含む第2版への同意が必要になる。第1版に同意したノードは、利用者が改めて同意するまでオフになる。プラグインの許可は、ワークフローとは別に、登録したプログラムと一緒にそのPCに保存する。複製や取り込みでできたプラグインのノードはオフである。そのPCでプログラムを登録して許可してあれば、オンにするときにもう一度聞くことはない。おしゃべりAIのノードをオンにしても会話は始まらない。会話の開始には[別の同意](cross-cutting.md#同意と外部への送信)が要る。

## 適用と開始

行のスイッチと「この経路を適用」の動作は同じである（`Core::start_workflow`）。

1. 未保存の変更があるとき「この経路を適用」は押せず、行のスイッチが「保存して開始する」「保存済みの版で開始する」（保存済みの版があるときだけ）「やめる」から選んでもらう。別のワークフローが動作中なら、両方の名前を挙げて確かめる。何かが動いている間、ボタンの名前は「停止して切り替える」になる。
2. 中核が、動いているものを止め、停止を確認できるまで待つ。
3. ワークフローとその版、翻訳エンジンが、利用者が確かめたときと同じかを中核が調べてから適用する。どれかが変わっていれば適用せず、そのことを知らせる。

**ワークフローをオンにすると、そのマイクと聞き取りが始まる**（2026-12-24の決定）。適用が済むと、オンのノードだけを通って音声認識のノードまで線がつながっているほうを始める（`native/ui/src/node_graph.rs`の`recorded_inputs`）。始めるときの決まりは、操作パネルのスイッチと同じである。音声認識モデルがないなど、足りないものがあれば、その入力はオフのままにして、何が足りないかを通知に出す。ワークフローはオンのままになる。2つの理由が同じなら、知らせるのは1回である。このPCの音声認識サーバーを止めたばかりのときは、終わるまで待ってから始める（`SpeechServers::recognition_ending`）。終わる前に始めようとすると中核が断るためである。待つ間に何かを始めるか止めるかしたときは、入力を始めない。「この経路を適用」のツールチップには、始まる入力の名前を出す。

メインウィンドウ、操作パネル、VRの中のパネルのどれでも同じである。起動したときは既定のワークフローを適用するだけで、入力は始めない。2つの入力は、これまでどおり単独でもオンとオフにできる。「この経路を適用」の並びに、入力を始めるボタンは置かない（2026-12-23の決定）。翻訳、読み上げ、ボイスチェンジャー、チャット読み取り、おしゃべりAIは、それぞれのスイッチでだけ始まる。ワークフローが決めるのは、その結果を流してよい先である。

行のスイッチをオフにすると、[すべて停止](#すべて停止)と同じ確認を出し、同じように止める。

既定のワークフローは、適用したあとも設定に従う（`Core::delivery_inputs`）。メッセージには、受け付けたときの設定にある言語プリセット、言語、翻訳エンジンを使う。適用したときのまま残るのは経路だけである。設定で経路をオフにするとすぐ効くが、適用したときにオフだった経路は、もう一度適用するまでオフのままになる。保存したワークフローは自分の言語を使い続ける。利用者が設定でそのプリセットの翻訳エンジンを変えると、[そのプリセットでの翻訳は止まる](cross-cutting.md#メッセージの受付と出力)。翻訳エンジンを使えず、中核がローカル翻訳に切り替えたときは、ローカル翻訳で続ける。

適用中のワークフローは記録しない。次に起動すると既定のワークフローを適用し、画面には最後に開いていたワークフローを出す。

## 動作中の表示

- 一覧の行、カード、ノードの詳細、キャンバスの上の名前は、同じ印を使う（2026-12-23の決定）。形で状態を表し、色を重ねる。

  | 印 | 状態 |
  |---|---|
  | 薄い輪 | オフ。または、直すところがなく止まっている |
  | 橙の輪 | オンだが何も動いていないワークフロー |
  | 回る弧 | 開始の準備中 |
  | 緑の輪と点 | 動作中 |
  | 橙の輪と「!」 | 直せる理由で止まっている |
  | 赤い輪と「×」 | 開始できなかった。または、状態が分からない |

- オンのワークフローの行は名前の下に、そのワークフローが使う入力と出力を小さなアイコンで並べる。絵柄はカードと同じで、動いている間は色が付き、止まっている間は灰色になる（2026-12-23の決定）。先に入力（マイク、スピーカー聞き取り、チャット読み取り、おしゃべりAI）、続けて出力（VRChatチャット送信、読み上げ、ボイスチェンジャー、字幕、ファイル）を置く。マイクが動いていれば、ワークフローのノードによらない収音でもここに出す。VRの中のパネルの行も同じである。
- アイコンの後ろに短い言葉を添えるのは、利用者の対応が要るときだけである。一部が失敗した、安全モードが一部を制限している、別の版が動いている、状態が分からない、のどれかを示す。失敗したもののアイコンは赤くする。オフの行に言葉を出すのは、保存元を読み込めない、読み取り専用、状態が分からない、のどれかのときだけである。場所が足りないときは言葉を優先し、入らなかったアイコンの数を「+2」のように示す。
- 「別の版が動作中」は、画面のワークフローが、オンにしたときのものと違うときに出す。編集したときや、設定で経路をオンにしたときがそうである。既定のワークフローは、[同意](#同意)の要るチャットボックスをオフにして動くが、それだけの違いは別の版とみなさない。また、既定のワークフローは動作中も設定の言語プリセット、言語、翻訳エンジンに従う。設定でそれだけを変えたときも、別の版とみなさない（どちらも2026-12-24の決定）。保存したワークフローは適用し直すまで元の言語で動くので、言語を変えると別の版とみなす。
- マイクと聞き取りのノードには音量を出す。適用中のワークフローに未保存の変更がある間も、変更していないノードの印は残し、線の流れは止める。
- このワークフローが始めたのではない収音は「ノード外で収音中」と表示する。
- 安全モードが止めている機能は、そのノードに表示する。
- ワークフローがオンなのに動いていないオンのノードは、その理由をカードに出す（2026-12-24の決定）。機能のスイッチはコントロールパネルに別にあり、字幕を出すか、VRChatへ送るかは設定で決まるためである。言葉は「パネルでオフ」のように短く、押すとコントロールパネルや、それを変えられる設定やページへ移る。ツールチップとノードの詳細には文の全体を出し、詳細には同じ場所へ移るボタンを置く。利用者がオフにしたものは灰色、モデルのように足りないものは橙で出す。文字入力のように利用者を待っているノードと、オフのワークフローには理由を出さない。
- 動いている出力のノードは、誰に届くかをカードに出す（VRChatのチャットボックス、VRChatの声、自分の字幕、自分のスピーカー、ファイル）。行き先をまとめるパネルや帯は置かない（2026-12-23の決定）。
- 状態が分からないときは、相手に聞こえているかもしれないと表示する。分からない状態を停止とは表示しない。
- メインウィンドウの下部バーには、[コントロールパネル](#コントロールパネル)と同じ、押して切り替えられる入力と出力のアイコンを並べる（`native/ui/src/node_graph/lights.rs`、2026-12-25の決定）。押すと各機能、VRChatへの送信（同意が済んでいるときだけ）、字幕オーバーレイをオンかオフにし、ファイルは「ファイルへの保存」を開く。足りないものがあるときや断られたときは、理由と用意する場所へのリンクを下部バーの中かすぐ上に出す。全部を並べる幅がないときは、失敗・切り替え中・動作中のものをバーに残し、「+N」のボタンで残りを上に開く。

## すべて停止

「すべて停止」はボトムバー、操作パネル、トレイメニューにある。ホットキーも割り当てられる（`stop_all`。初めは未割り当て）。グラフのダイアログを開いている間もボトムバーを使える。「モデル」「ホットキー」「リソース」「設定」のダイアログにはボトムバーを置かない。

ファイルへの記録も一緒に終わるので、止める前に確認を挟む（2026-12-23の決定）。デスクトップ画面（ボトムバー・操作パネル）とVR（手首ランチャーの「すべて停止」ボタン・VRのパネルの動作中ワークフロー行）のいずれも確認ダイアログを開かず、その場のボタン自体を5秒間だけ危険色の確認ボタンへ差し替える（2026-12-25の決定）。確認ボタンには残り時間を減っていくバーで表示し、連打による誤確定を防ぐため差し替え直後の0.4秒間は2回目の押下を受け付けない。5秒以内に押すと実行し、5秒経つかデスクトップでEscキーを押すと元のボタンに戻る。ボトムバー、動作中のワークフローのスイッチ、操作パネル、トレイメニュー、ホットキー、VR手首ランチャーのどれから押しても同じ確認状態へ入る。利用者が確定するまで何も止めない。ホットキーとトレイメニューはメインウィンドウを前に出して確認を出し、操作パネルに確認が出ているときは操作パネルを前に出す。メインウィンドウに出す確認は一度に1つである。[未保存の編集](#編集と保存)の確認中に押すと、編集をそのまま残してこの確認に替わる。この確認中にアプリの終了か再起動を選ぶと、そちらの確認に替わる。

経路、ファイルへの記録、翻訳、モデルと実行環境のダウンロード、ASTAROTが起動した音声サーバーを止める。記録だけを止める操作はほかにない（2026-12-23の決定）。外部サーバーとは接続だけを切り、サーバーは止めない。ノードの設定は変えない。

VRChatとの接続（OSC）も閉じる。接続は、チャットボックスへ送る次のメッセージ、ミュート連動がオンのマイクの開始、VRChatへ送るワークフローの開始のどれかで開き直す。入力欄に文字を入れただけでは開かない。それまで入力中の表示は出ないが、エラーにはしない。停止より前に受け付けた文は送らず、接続も開かない。

結果は、経路、ダウンロード、音声サーバー、翻訳、外部への接続の5つに分けて出す（`StopReport`）。それぞれ、停止済み、動作中、未確認のどれかである。5つとも停止済みになったときだけ、停止が終わったと知らせる（[契約](contracts.md)のCT-26）。

停止を確認したあとは、グラフの道具のすぐ下の1行に、すべて停止中であることと、ノードのオンとオフは変わっていないことを出す（2026-12-24の決定）。その分だけキャンバスは低くなるが、カードはウィンドウの同じ場所に残る。右端の「止める前に戻す」は、使っていた機能をオンに戻す。

- そのあと経路か設定が変わっていれば、そのことを出し、代わりにコントロールパネルを開くリンクを置く。
- おしゃべりAIと、同意が要るノードへ出力が流れる機能はオフのままにする。チャットボックスへ送るマイクもオフのままになる。
- 手入力のメッセージは再送しない。
- ファイルへの記録を再開するには、保存先をもう一度確かめてもらう。
- 戻す動作は全体で10秒までである。それまでに始まらない機能があれば、失敗と知らせる。

「読み上げを停止」と「ASTAROTの音声出力をミュート」は、止める範囲がもっと狭い。[停止とミュート](cross-cutting.md#停止とミュート)に書いてある。

## プラグイン

プラグインのノードは、利用者がそのPCに登録したプログラムを動かす。やり取りの形、制限、プログラムの保管は[確定文のプラグイン](external-interfaces.md#確定文のプラグイン)にある。画面での操作は次のとおり。

- プラグインの登録、一覧、状態の確認、更新、削除は、設定の「プラグイン」ページ（`PageId::Plugins`）でまとめて扱う。プラグインのノードのパネルでは、使うノードを選び、状態を確かめ、そのノードが宣言した非秘密パラメーター（文字列、整数、小数、オンオフ、選択肢）の入力欄をワークフローごとに編集でき（再許可は求めず、既定値へ戻せる）、設定ページへ移動する。登録済みのプラグインは「ノードを追加」一覧にもADR-028と揃った名前（例：「文の変換（プラグイン名）」）で並び、選ぶとそのプラグインが入ったオフ状態のノードを直接置ける。
- 「パッケージを選ぶ（.astarot-plugin）」、「フォルダーを選ぶ」、プラグインページへの`.astarot-plugin`ファイルやプラグインフォルダーのドラッグ＆ドロップ、「登録」（見本のとき）、「パッケージで更新」、「フォルダーで更新」のいずれも、プログラムをコピーする前に「このプラグインを許可しますか」と聞く。確認の画面にはプログラムのID、版、ライセンス、ファイル名、実行ファイルのSHA-256（`.astarot-plugin`からの導入時はパッケージ全体のSHA-256も併記）、そのプラグインが宣言する全ノード名と機能種別と設定項目数の一覧、さらに`plugin.json`に列挙された付属ファイルの一覧を出し、4つの項目にチェックを付けてもらう。渡すのは確定した文とそのプラグイン自身が宣言した非秘密の設定だけでありアプリの共通設定やAPIキーは渡さないこと、プラグインが利用者の権限で動き、ファイルとネットワークを使えること、両側で使うと受け取った文がVRChatで見えるおそれがあること、確認は1回だけであることの4つである。プロトコル3では宣言した操作の一覧にVRで使える操作の印を付け、宣言した権限（`resident`、`input`、`event`、`actions`、`network`）ごとにチェックを求める。登録済みのプラグインIDと同じパッケージをドロップまたは選択したときは更新の再同意案内つきで同じ画面を開く。悪意のあるプラグインは防げないという警告も出す。「許可しない」を選ぶと、何もコピーせず、何も変えない。
- 登録しただけでは動かない。設定の「プラグイン」ページで「更新」するとコピーを入れ替え、「削除」で消す。ノードのパネルで「選択」を押すと、登録済みのノードをそのワークフローのノードに割り当てる。
- 許可は登録したコピーに対するものである。別のノードやワークフローに置いたときも、つなぎ方や出力先を変えたときも、もう一度は聞かない。プログラムを更新するときは聞く。更新のあとも、開いているワークフローでオンだったノードはオンのままにする。つなぎ方が合わないノードはオフにし、理由を伝える。ほかの保存済みのワークフローは前のコピーを指しているので、次に読み込むと、そのプラグインのノードはオフになる。ノードで「選択」を押すと新しいコピーに替わり、このときは何も聞かない。
- 0.10.0-beta.2で登録したコピーには、この許可がない。その版ではノードごとに聞いていたからである。「選択」かノードのスイッチを押したときに、そのコピーについて1回だけ聞く。
- プラグインのノードは1つの入力を受け、出力専用シンク（`text.sink`）として動かすか、字幕、翻訳、読み上げ、SRT、TXT、訳文のSRT、同意済みのチャットボックス、または別のプラグインへつなぐ（直列は最大4段・合算6秒上限で、未計測のプラグイン枠とともにリソース画面へ表示する）。使えないつなぎ方のときは、ノードをオンにしようとしたときに、何を変えればよいかを伝える。登録したコピーがなくなったか、書き換えられていたときは、削除して登録し直すように伝える。
- 同じプラグインを、聞き取った声や画面の文を受け取る場所と、VRChatへ送る場所（チャットボックスや仮想マイクへつながる読み上げ）の両方で使うことができる。そのプラグインが、受け取った文をVRChatへ運ぶおそれがある。編集で1つのプログラムがワークフローの両側に置かれたときは、「元に戻す」の付いた警告で知らせる。編集はそのまま残り、両側にあるあいだは、ノードのカードとパネルにも警告を出し続ける。ほかのワークフローは、この警告では調べない。登録するときの確認は、ほかのワークフローで使う場合も含む。作業フォルダーはノードごとに分け、同じノードでも、ほかの人の声や画面の文を受け取るときと、自分の声や入力した文を受け取るときで分ける。うっかり混ざることを防ぐためである。悪意のあるプラグインは防げず、警告にもそう書く。
- 失敗したプラグインは止まったままになり、パネルに動かし直す方法（ワークフローの適用）を出す。ワークフローに変更がなくても、このときは適用できる。ログにはノード、プラグイン、理由を残す。
- 編集しているあいだ、動いているプラグインは保存したワークフローのつなぎ方のまま動く。つなぎ方や出力先を変えて保存すると、もう一度適用するまで止まる。
- `protocol: 3`（[ADR-034](../adr/adr-034-resident-plugins-inputs-events-and-actions.md#adr-034-能力別の登録時同意のもとで常駐プラグイン受信側扱いの入力ノードイベントポート安全な画面アクションを解禁する日本語版)）では、常駐プラグインが受信側扱いの外部テキスト入力ノード（`text.input`、字幕・ファイル記録・非公開シンクなどローカル出力にのみ接続可能）、`Event`送受信ノード（`event.source`・`event.sink`）、引数なしの安全な操作を提供できる。稼働中の操作はコントロールパネルとタスクトレイへ出し、VRオーバーレイメニューには`vr_menu: true`の操作とVR通知欄の障害・状態通知だけを出す（Issue #2793）。登録・同意・更新・削除はデスクトップ専用である。

## 記録するもの

| 内容 | 場所 | 書き出しに含めるか |
|---|---|---|
| ノード、線、名前、位置、幅、おしゃべりAI、アバター連携、チャットボックスの同意 | `<id>.astarot-graph.json` | 含める。同意と、デバイスのようにこのPCだけのものは除く（[書き出したファイルの形式](data-and-persistence.md#書き出したファイルの形式)）。3つのプリセットの言語とエンジンも入る |
| 一覧の並び順 | `workflow-order.json`。削除した番号は`workflow-reserved.json` | 含めない |
| 最後に開いたワークフロー、ワークフローごとの倍率と表示位置、ホイールの働き、流れの表示、配線の案内を表示したかどうか | 状態のフォルダーの`graph-view-state.json` | 含めない |
| サイドバーを畳んだか、初回設定のカードを閉じたか | `config.json` | 含めない |
| 登録したプラグインと許可 | `plugins/registry.json`と、コピーごとのフォルダーにある`allowed` | 含めない |

`graph-view-state.json`を読めないとき、表示は既定から始まる。動作しているものは、このファイルに左右されない。

## アプリを使わない編集

開発用の道具`astarot-graph`は、ASTAROTを起動せずに保存済みのワークフローを編集する。配布物には入っていない。コマンドは[アプリを起動せずに計画を編集する](../development.md#アプリを起動せずに計画を編集する)にある。
