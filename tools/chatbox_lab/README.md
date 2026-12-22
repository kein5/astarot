# Chatbox lab

[日本語版](#チャットボックスラボ日本語版)

Tools for collecting VRChat chatbox screenshots to train ASTAROT's own chatbox detector. The upstream VRCT detector may not be shipped with ASTAROT, and its outputs may not be used for training, so the data comes only from this lab.

Capture only in the lab's own local test instance, or in an invite-only instance of the lab's private world joined by the lab's own accounts. Never capture other people, and do not publish the collected images, since avatars that appear in them belong to their creators.

## Parts

| Path | What it does |
|---|---|
| `unity/Runtime/ChatboxLabDirector.cs` | UdonSharp. Every few seconds it moves the speaker (the first client, instance master) to a zone, and the camera client to a random distance and angle in front of it. |
| `unity/Editor/ChatboxLabSceneBuilder.cs` | Builds `Assets/ChatboxLab/ChatboxLab.unity`. Eight plain zones with different backgrounds and light, plus signs with text as hard negatives. Each zone has post-processing set from the reference camera. It uses no third-party assets apart from three OFL fonts. |
| `unity/Editor/ChatboxLabThemes.cs` | Ten more zones that look like common VRChat worlds: a Japanese room, a night rooftop, a club, a cafe, a mirror lounge, a park, a beach, a sci-fi lobby, a classroom and an avatar gallery. They have ceilings and lamps, sky domes, glowing signs, video screens, mirrors, and dark world-info panels with white text, which look most like a chatbox. |
| `unity/Editor/ChatboxLabPreview.cs` | Renders each zone to `~/.cache/vrct-vox-chatbox-lab/previews/` for review. |
| `unity/Editor/ChatboxLabBuild.cs` | Builds the world bundle with the SDK and copies it to `~/.cache/vrct-vox-chatbox-lab/world.vrcw`, or uploads it as a private world and keeps its id in `world-id`. The SDK needs you to be signed in. |
| `unity/Editor/ChatboxLabRemote.cs`, `unity_remote.py` | Run the lab's menu actions (build the scene, render previews, build, upload) in an editor that is already open, since batch mode cannot open the same project. |
| `launch_clients.py` | Starts the test clients through Proton, as the SDK's Build & Test does on Windows. Each client gets its own profile and OSC ports, and all join a hidden local instance, or with `--online` an invite-only instance of the uploaded world. |
| `yolox/` | Trains YOLOX-Tiny from Megvii's COCO weights (Apache-2.0), exports ONNX in the layout `BubbleDetector` reads, and holds the dataset split and settings. Adapted from upstream VRCT's training tools (MIT). |

Until 0.6.0 the lab also had `collect.py`, which sent chat text over OSC and captured the camera client's window, and `label.py`, which labelled the frames with the PP-OCR lines of the sent message. Both ran on the Python backend's window capture and OCR and went with it (#285); the dataset of the published detector was made with them. A new dataset needs a collector and a labeller built on the core (`native/ocr-runtime`).

## Setup

1. Create a Unity 2022.3.22f1 project with `com.vrchat.worlds`. Copy `unity/Runtime/*.cs` to `Assets/ChatboxLab/` and `unity/Editor/*.cs` to `Assets/ChatboxLab/Editor/`. For Japanese text, copy M PLUS 1p, Zen Kaku Gothic New and BIZ UDPGothic (`*-Regular.ttf`, SIL Open Font License, from Google Fonts) to `Assets/ChatboxLab/Fonts/`.
2. Run **VRCT-VOX > Build Chatbox Lab Scene** twice: the first run creates the U# program asset, the second builds the scene. Batch mode also works:
   `Unity -batchmode -projectPath <project> -executeMethod ChatboxLabSceneBuilder.BuildScene -quit`.
3. Sign in under **VRChat SDK > Show Control Panel**, then run **VRCT-VOX > Build Chatbox Lab World**.
4. Run `python tools/chatbox_lab/launch_clients.py --clients 2`. It uses the VRChat account already signed in on this PC.
5. Once both clients are in the world, collect frames (see above: the collector of 0.5 is gone).

In the local test instance only the account's own avatars load; on VRChat's servers, avatars by other creators are expected to load too. Create the private world once with **Build and Upload** in the SDK panel, then run `python tools/chatbox_lab/unity_remote.py save-world-id`; later uploads can use `unity_remote.py upload`. Sign the camera profile in to the lab's second account, start the clients with `launch_clients.py --online`, and invite the camera account from the speaker if VRChat does not let it in by the link.
6. Close the clients with `python tools/chatbox_lab/launch_clients.py --stop`.
7. Label each session (see above: the labeller of 0.5 is gone).

## Training

The training environment lives in `~/.cache/vrct-vox-chatbox-lab/train`:

- `yolox-src`: YOLOX at commit `6ddff4824372906469a7fae2dc3206c7aa4bbaee` (main, 2025-06-08). Tag 0.3.0 predates the `get_dataset` API.
- `yolox_tiny.pth`: from the YOLOX `0.1.1rc0` release, SHA-256 `9de513de589ac98bb92d3bca53b5af7b9acfa9b0bacb831f7999d0f7afaee8f0`.
- `venv`: Python 3.14 (the version `mise.toml` pins) with PyTorch 2.9 (CUDA 12.6) and torchvision 0.24, the first releases with Python 3.14 wheels, plus pycocotools, onnx, onnxruntime, loguru, thop, tabulate and scikit-image (0.26 or later on Python 3.14), and the rest of YOLOX's requirements that its modules import: opencv-python, tqdm, psutil and tensorboard. YOLOX's onnx-simplifier is not needed (`export.py` does not use it) and has no Python 3.14 wheels. The published detector was trained with PyTorch 2.7, before this move.

```sh
T=~/.cache/vrct-vox-chatbox-lab/train
$T/venv/bin/python tools/chatbox_lab/yolox/prepare.py
PYTHONPATH=$T/yolox-src $T/venv/bin/python tools/chatbox_lab/yolox/train.py -b 8
PYTHONPATH=$T/yolox-src $T/venv/bin/python tools/chatbox_lab/yolox/export.py
```

---

# チャットボックスラボ（日本語版）

ASTAROT独自のチャットボックスの検出モデルを学習するために、VRChatのチャットボックスのスクリーンショットを集める道具です。上流のVRCTの検出モデルはASTAROTに同梱できず、その出力を学習に使うこともできません。そのため、データはこのラボだけで作ります。

撮影するのは、ラボ専用の手元の試験用インスタンスか、ラボのアカウントだけが入る、ラボの非公開ワールドの招待制のインスタンスだけです。ほかの人は決して撮影しません。写ったアバターは作者のものなので、集めた画像は公開しないでください。

## 部品

| パス | すること |
|---|---|
| `unity/Runtime/ChatboxLabDirector.cs` | UdonSharp。数秒ごとに、話し手（最初のクライアント、インスタンスのマスター）をある区画へ、撮影用のクライアントをその前の無作為な距離と角度へ移す。 |
| `unity/Editor/ChatboxLabSceneBuilder.cs` | `Assets/ChatboxLab/ChatboxLab.unity`を作る。背景と光の違う8つの簡単な区画と、見分けにくい不正解の例になる文字の看板を置く。各区画には、基準のカメラから設定したポストプロセスがある。3つのOFLのフォントのほかに、第三者のアセットは使わない。 |
| `unity/Editor/ChatboxLabThemes.cs` | よくあるVRChatのワールドに似せた区画を10個足す。和室、夜の屋上、クラブ、カフェ、鏡のあるラウンジ、公園、浜辺、SF風のロビー、教室、アバターのギャラリー。天井と照明、空のドーム、光る看板、映像のスクリーン、鏡、チャットボックスにいちばん似た、暗い背景に白い文字のワールドの説明パネルがある。 |
| `unity/Editor/ChatboxLabPreview.cs` | 見直すために、各区画を`~/.cache/vrct-vox-chatbox-lab/previews/`に描き出す。 |
| `unity/Editor/ChatboxLabBuild.cs` | SDKでワールドのバンドルをビルドし、`~/.cache/vrct-vox-chatbox-lab/world.vrcw`に写す。または、非公開のワールドとしてアップロードし、そのIDを`world-id`に残す。SDKにサインインしている必要がある。 |
| `unity/Editor/ChatboxLabRemote.cs`、`unity_remote.py` | すでに開いているエディターで、ラボのメニューの操作（シーンの作成、プレビューの描き出し、ビルド、アップロード）を実行する。バッチモードでは、開いているプロジェクトを開けないため。 |
| `launch_clients.py` | WindowsのSDKのBuild & Testと同じように、試験用のクライアントをProtonで起動する。クライアントごとに専用のプロファイルとOSCのポートを持ち、全員が隠れた手元のインスタンスに入る。`--online`を付けると、アップロードしたワールドの招待制のインスタンスに入る。 |
| `yolox/` | MegviiのCOCOの重み（Apache-2.0）からYOLOX-Tinyを学習し、`BubbleDetector`が読む並びでONNXを書き出す。データセットの分け方と設定もここにある。上流のVRCTの学習の道具（MIT）を手直ししたもの。 |

0.6.0までは、OSCでチャットの文を送って撮影用のクライアントのウィンドウを撮る`collect.py`と、送ったメッセージのPP-OCRの行でフレームに印を付ける`label.py`もありました。どちらもPythonのバックエンドのウィンドウの撮影とOCRの上で動いていたので、一緒になくなりました（#285）。公開した検出モデルのデータセットは、この2つで作りました。新しいデータセットを作るには、中核（`native/ocr-runtime`）の上に、集める道具と印を付ける道具を作る必要があります。

## 準備

1. `com.vrchat.worlds`の入ったUnity 2022.3.22f1のプロジェクトを作ります。`unity/Runtime/*.cs`を`Assets/ChatboxLab/`へ、`unity/Editor/*.cs`を`Assets/ChatboxLab/Editor/`へ写します。日本語の文字のために、M PLUS 1p、Zen Kaku Gothic New、BIZ UDPGothic（`*-Regular.ttf`、SIL Open Font License、Google Fontsから）を`Assets/ChatboxLab/Fonts/`へ写します。
2. **VRCT-VOX > Build Chatbox Lab Scene**を2回実行します。1回目でU#のプログラムのアセットができ、2回目でシーンができます。バッチモードでも動きます。
   `Unity -batchmode -projectPath <プロジェクト> -executeMethod ChatboxLabSceneBuilder.BuildScene -quit`
3. **VRChat SDK > Show Control Panel**でサインインしてから、**VRCT-VOX > Build Chatbox Lab World**を実行します。
4. `python tools/chatbox_lab/launch_clients.py --clients 2`を実行します。このPCですでにサインインしているVRChatのアカウントを使います。
5. 2つのクライアントがワールドに入ったら、フレームを集めます（上のとおり、0.5の集める道具はなくなりました）。

手元の試験用のインスタンスでは、そのアカウント自身のアバターだけが読み込まれます。VRChatのサーバーでは、ほかの作者のアバターも読み込まれる見込みです。非公開のワールドは、SDKのパネルの**Build and Upload**で1回だけ作り、そのあとで`python tools/chatbox_lab/unity_remote.py save-world-id`を実行します。以後のアップロードには`unity_remote.py upload`を使えます。撮影用のプロファイルでラボの2つ目のアカウントにサインインし、`launch_clients.py --online`でクライアントを起動します。リンクからVRChatに入れないときは、話し手から撮影用のアカウントを招待します。
6. `python tools/chatbox_lab/launch_clients.py --stop`でクライアントを閉じます。
7. セッションごとに印を付けます（上のとおり、0.5の印を付ける道具はなくなりました）。

## 学習

学習の環境は`~/.cache/vrct-vox-chatbox-lab/train`にあります。

- `yolox-src`: YOLOXのコミット`6ddff4824372906469a7fae2dc3206c7aa4bbaee`（main、2025-06-08）。タグ0.3.0は`get_dataset`のAPIより前のもの。
- `yolox_tiny.pth`: YOLOXの`0.1.1rc0`のリリースから。SHA-256は`9de513de589ac98bb92d3bca53b5af7b9acfa9b0bacb831f7999d0f7afaee8f0`。
- `venv`: Python 3.14（`mise.toml`が固定している版）と、Python 3.14のwheelがある最初の版のPyTorch 2.9（CUDA 12.6）とtorchvision 0.24。ほかにpycocotools、onnx、onnxruntime、loguru、thop、tabulate、scikit-image（Python 3.14では0.26以降）と、YOLOXのモジュールが読み込む残りの依存のopencv-python、tqdm、psutil、tensorboard。YOLOXのonnx-simplifierは要らず（`export.py`は使いません）、Python 3.14のwheelもありません。公開した検出モデルは、この移行の前にPyTorch 2.7で学習しました。

```sh
T=~/.cache/vrct-vox-chatbox-lab/train
$T/venv/bin/python tools/chatbox_lab/yolox/prepare.py
PYTHONPATH=$T/yolox-src $T/venv/bin/python tools/chatbox_lab/yolox/train.py -b 8
PYTHONPATH=$T/yolox-src $T/venv/bin/python tools/chatbox_lab/yolox/export.py
```
