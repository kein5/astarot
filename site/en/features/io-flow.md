# Inputs and outputs

Choose which inputs to send to the VRChat chatbox and VR subtitles. You can save these choices as a workflow.

## Make a workflow in the route graph

On the control panel, open **Inputs and outputs** and press **Open node graph**. To copy the default workflow, press the **Edit a copy** icon at the upper left of the graph. To copy another one, open its menu in the list with the right mouse button or Shift+F10 and choose **Duplicate**. **New workflow** starts from a template. Turn on the cards you want, and select a card to change its details, such as the language preset on a translation. The **Save workflow** icon at the upper left of the graph leaves the current conversation running.

You make, change and save workflows in the graph only. If you open another workflow or the settings, or quit, before you save, ASTAROT asks first. **Keep editing** takes you back with your edits as they were. Edits you discard cannot be brought back.

## Apply a workflow in the control panel (beta)

Open **Inputs and outputs** and choose the workflow. Check the destinations and the memory estimates. To change it, press **Open in graph**. If the graph holds unsaved edits, ASTAROT asks about them first. **Stop all and apply** turns off the six switches and stops Talk AI. Turn on the features you want to use. The device's output settings still apply. To go back, select **Default** and apply it. Your copies stay in the list.

## Save text, subtitles or speech

In the graph, select an input card in your copy and turn on the formats under **File outputs**. TXT saves the original text. SRT saves the original subtitles or the first translation. WAV saves speech before voice conversion. WAV for typed messages excludes Talk AI proxy replies. Turn on text to speech for WAV.

If speech stops unexpectedly, you can play the WAV file to hear the audio saved up to that point. If no speech audio arrives, ASTAROT does not create a WAV file.

Save the workflow, then apply it in the control panel. Under **Inputs and outputs**, enter the full path to an existing folder and press **Check destination folder**. Check the resolved path. If it points to the folder you want, press **Start saving the selected outputs**. Muting the app leaves saving on. TXT and SRT still save any text that arrives. Muting cancels speech synthesis, so no new speech goes to WAV until you unmute. Press **Stop all** to end saving, and confirm it. This also stops the microphone, translation and speech, so turn on what you need again afterwards.

Choose a drive that supports hard links. Otherwise, files keep their .part suffix and the app reports them as incomplete. After you press **Stop all**, wait for the save to finish before closing the app or disconnecting the drive. The app still needs to write the last data and finish the files.

The desktop shows the numbers of saves still in progress and recent saves that finished. Check the number before disconnecting the drive. In **Inputs and outputs** on the desktop, note any missing data times and file locations before choosing **Dismiss reviewed warnings for completed saves**. Starting another save keeps these warnings. Closing the app clears them.

Keep the folder in place until saving finishes. If the folder moves while the app finishes a file, check **Inputs and outputs** on the desktop for the last known path or file name. If only the name appears, search for it in your file manager. The app does not track files moved after the check.

Before adding file outputs to a workflow you use with an older version, duplicate it and edit the copy. If you already changed the original, clear all file outputs and save the workflow again in this version. This restores the format older versions can read.

If the folder fills up, check the file name and the time of the gap. To find unfinished files after a restart, apply the workflow again, enter the folder and press **Find unfinished files in this folder**. On Linux, the app keeps temporary files in a private subfolder named `.astarot-parts-<UID>`, where `<UID>` is your user number. It also looks for older files directly in the selected folder if it can list that folder. If the app cannot check the private subfolder, it warns you and still lists any older files it finds. Keep a copy of the .part file before trying to recover it.

If someone renames the private subfolder, the search misses its files. Even if the search finds nothing, ask whoever renamed the folder for its new location. Enter that folder as the destination and run the search again to find its `.part` files.

The search lists up to 64 files in total. On Linux, it checks the private subfolder first. If it finds 64 files there, it skips the selected folder without a warning. To check both locations yourself, show hidden files in your file manager. Look for names starting with `astarot-` and ending in `.part` in both `.astarot-parts-<UID>` and the selected folder itself. On Windows, check the selected folder directly.

## Share a workflow

Enter the full path to a new .json file. Choose **Preview shared settings**, review the contents and press **Check destination folder**. Check the resolved path before you press **Save as a new JSON file**. The file leaves out the workflow name, device names, folder, keys and conversations. If export fails, a partial file may remain. Choose a new file name and export again before sharing.

To receive a workflow, enter the path to the shared file and choose **Import as a stopped copy**. Check the devices and models on this computer before applying the copy. Importing starts nothing.

## Connect more than one input

A translation node can take text from several sources. Connect typed chat and the output of speech recognition to its input. Both wires stay connected. A plugin takes only one input. Connecting another source replaces the first wire.
