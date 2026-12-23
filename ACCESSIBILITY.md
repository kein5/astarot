# Accessibility

[日本語版](#アクセシビリティ日本語)

ASTAROT puts captions, text to speech and chat reading into one app, so that people who find hearing, speaking or reading hard can still hold a conversation in VRChat. This page lists the help the app gives, how the app itself tries to be easy to use, and what it cannot do yet.

This page describes 0.9.0, the current stable version. What is marked "(beta)" is only in the 0.10.0 beta.

If you still use 0.8.0, read [this page as it was in the 0.8.0 release](https://github.com/kein5/astarot/blob/v0.8.0/ACCESSIBILITY.md). It describes 0.7.0 and marks what was planned for 0.8.0. The main window and some features of 0.8.0 are different from those of 0.9.0.

## Help the app gives

### Hearing

- **Captions in VR.** Captions appear inside SteamVR. "Show captions (single line)" shows what other people say, from the game's audio. "Show captions (multiple lines)" also shows your own words and the text that chat reading found. You can change where the captions appear (the headset or either hand), their size, how long they stay and how see-through they are.
- **Captions on a stream.** The OBS browser source shows the same lines in OBS. Turn it on under Settings → Advanced.
- **Captions on the desktop.** "Show captions on the desktop" shows what your microphone heard, with its translation, above other windows, including VRChat played without a headset. Clicks pass through to the window below. Other people's words do not appear there (see [Known limitations](#known-limitations)).
- **Telling speakers apart.** With a diarization model, the captions from the game's audio carry a letter for each voice (A, B, …).
- **Not implemented: notes for sounds.** Notes such as [applause] for sounds that are not speech ([#386](https://github.com/kein5/astarot/issues/386)). No version of the app has this yet.

### Speaking

- **Text to speech (TTS).** The app reads aloud the text you type and the translation of what you said into the microphone. To let people in VRChat hear it, the voice goes through a virtual microphone (a virtual audio cable). On Windows the app cannot create one, so it has to be installed separately.
- **Typing a message.** Type in the control panel, which opens from the tray icon, or in Quick Chat, a small window that a hotkey opens over the game. On Windows and on Linux with X11 the hotkey is Ctrl+Shift+Q, unless you had set another one.
- **Voice changer (RVC).** Your voice is changed into the voice of the model you choose. It has its own switch, separate from text to speech.
- **Stop and mute.** Speech can be stopped, and the app's voice muted, from the control panel, from Settings or with a hotkey.
- **Saved phrases (experimental).** Turn on "Saved phrases" under Settings → Experimental, then save up to 8 phrases and send and read aloud each one with its own hotkey. A phrase can play a sound file you prepared (WAV) instead of being read aloud.
- **Checking recognized lines before they are sent (beta).** With "Check recognized lines before sending" under Settings → Speech recognition (ASR), what the microphone recognizes waits in the message box of the control panel, so that you can correct a misheard line or leave it out.

### Seeing

- **Chat reading (OCR).** The app reads the text in VRChat's chat bubbles, translates it, and shows it in the captions in VR (multiple lines) and in the OBS browser source, at the size you choose. It does not read this text aloud.
- **Text size and font.**
  - The app's windows: the UI size (40% to 200%) and the font, under Settings → Appearance.
  - Captions on the desktop: the text size and how dark the background is.
  - Captions in VR: the size and the opacity.
  - OBS browser source: the text size, color and outline.
  - "Caption font" sets the font of the captions in VR. The font of the captions on the desktop cannot be changed.
- **Theme.** Six dark themes, or your own two colors.

### Choosing what the app shows

- **Used for.** At the top of Settings, choose where you use ASTAROT (VR, desktop or both) and what for. Settings then shows the pages and rows those uses need. "Captions and reading support" is the use for following other people in the same language: it keeps speech recognition, chat reading, captions and devices in sight. The choice turns nothing on or off, and the search in Settings still finds everything.
- **First-run setup.** On a new install, setup first asks the UI language, where you use ASTAROT and what for. One checkbox offers display settings that fit your choices, such as larger text (desktop captions at 36 px and 80% opacity, the window at 120%). It is not ticked for you, and nothing is applied unless you tick it.

## How the app itself tries to be easy to use

- **Keyboard.** The buttons, switches, input boxes and option lists are made to work with the keyboard.
  - Move with Tab. The focused control gets a ring in the color of the theme.
  - Sliders move with the arrow keys, Home and End. Page Up and Page Down do nothing.
  - On a closed option list, Up and Down change the setting at once. Press Enter or Space to see the choices first, and Esc to close them.
  - In the beta, the main window opens on the graph of your workflows. You can connect, resize, duplicate and delete nodes with the keyboard as well as with the mouse. Renaming a node needs the mouse, and so does placing a new node unless the window is 620 px wide or narrower.
- **Hotkeys.** Under Settings → Hotkeys you can assign keys to show or hide the window, open Quick Chat, stop speech, mute, and turn translation, voice recognition, TTS and the voice changer on or off. Only Quick Chat has a key at first.
  - Hotkeys pause while the Hotkeys or Saved phrases page is open. In the beta they pause only while the window with that page has the focus.
  - On Linux with Wayland, hotkeys work only in the beta, and only if your desktop supports them.
- **Screen readers.** The app tells the operating system the names and states of its controls, and announces its status messages. Using the app from start to finish with a screen reader has not been checked.
- **Contrast.** Light text on a dark background. Tests check that the text colors of every theme reach a contrast of at least 4.5:1, the WCAG AA level for normal text. They do not check every screen.
- **Reduced motion.** When the operating system asks for less motion (on Windows, "Animation effects" turned off), the app stops its animations.
- **Languages.** The app's screens are in Japanese and English.

## Known limitations

- **Other people's words are not in the captions on the desktop.** Those captions show only what your own microphone heard, in 0.9.0 and in the beta. What other people say appears in the captions in VR and in the OBS browser source.
- There is no list of earlier messages on the desktop. A line is gone when its caption disappears.
- Screen readers cannot read what the app shows in VR (the captions and the VR UI). It is sent to SteamVR as images.
- The VR UI of 0.9.0 shows the latest caption of your own voice and has no switches. In the beta after 0.10.0-beta.2, you can turn workflows on and off in VR instead. Opening its panel takes a controller in each hand. You cannot type in VR.
- In 0.9.0, leave "Check recognized lines before sending" off. A line it holds back does not appear in the message box, so you cannot send it.
- How accurate the captions and chat reading are depends on the microphone, the noise around you, how you speak, the language, and the engine and model you choose. Mistakes happen. Check anything important with the other person.
- There is no light or high-contrast theme, and the app does not follow the operating system's high-contrast (forced colors) mode.
- There is no switch in the app to reduce motion. The app follows the operating system's setting.
- Using every screen with the keyboard alone has not been checked from end to end.

## Getting help

- To learn how to use the app, see the user guide and [SUPPORT.md](SUPPORT.md).
- If a feature on this page does not work for you, or something is hard to use, open a [bug report](https://github.com/kein5/astarot/issues/new?template=bug_report.yml) or a [feature request](https://github.com/kein5/astarot/issues/new?template=feature_request.yml) and include "accessibility" in the title. Please say what you use (for example a screen reader or the keyboard alone) and where you got stuck.
- Remove personal data, such as voice recordings and chat text, from anything you attach. See [SUPPORT.md](SUPPORT.md).

---

## アクセシビリティ（日本語）

ASTAROTは字幕と読み上げとチャットの読み取りを1つにまとめたアプリです。聞くことや話すこと、文字を読むことに困りごとがある人もVRChatで会話できるようにします。この文書には、アプリが提供する支援と、アプリ自体の使いやすさへの配慮と、まだできないことを書きます。

この文書は今の正式版の0.9.0について書いています。「（ベータ）」と付けたものは0.10.0のベータ版だけにあります。

0.8.0を使っている場合は、[0.8.0を公開したときのこの文書](https://github.com/kein5/astarot/blob/v0.8.0/ACCESSIBILITY.md#アクセシビリティ日本語)を見てください。0.7.0について書いたもので、0.8.0の機能は予定として載っています。0.8.0は、メイン画面と一部の機能が0.9.0と違います。

### アプリが提供する支援

#### 聞こえの支援

- VRの字幕：SteamVRの中に字幕を出します。「字幕（一行）を表示する」ではゲームの音声から認識した相手の発言が出ます。「字幕（複数行）を表示する」では自分の発言とチャット読み取りで読んだ文も出ます。出す位置（ヘッドセットか左右の手）、大きさ、表示時間、透明度を変えられます。
- 配信の字幕：OBSブラウザソースで、同じ文をOBSに出せます。「設定」→「高度な設定」でオンにします。
- デスクトップの字幕：「デスクトップに字幕を表示する」をオンにすると、マイクで認識した文とその訳文を、ほかのウィンドウの上に重ねて出します。ヘッドセットを使わないVRChatの画面にも出ます。クリックは字幕を通り抜けて下のウィンドウに届きます。この字幕に相手の発言は出ません（[既知の制限](#既知の制限)）。
- 声の区別：話者分離のモデルを使うと、ゲームの音声の字幕に声ごとの印（A、B…）が付きます。
- 音の注記（未実施）：話し声でない音に、[拍手]のような注記を字幕で付ける機能です（[#386](https://github.com/kein5/astarot/issues/386)）。どの版にもまだありません。

#### 話すことの支援

- テキスト読み上げ（TTS）：入力した文と、マイクで話した内容の訳文を読み上げます。VRChatの相手に届けるには、声を仮想マイク（仮想ケーブル）に通します。Windowsではアプリが仮想マイクを作れないので、別に入れる必要があります。
- 文の入力：トレイのアイコンから開くコントロールパネルか、入力の小窓（Quick Chat）で文を送ります。小窓はゲームの上にホットキーで開く小さなウィンドウです。キーはWindowsとX11のLinuxではCtrl+Shift+Qです。前から別のキーを設定していたときは、そのキーのままです。
- ボイスチェンジャー（RVC）：自分の声を選んだモデルの声に変えて届けます。読み上げとは別のスイッチでオンとオフを切り替えます。
- 停止とミュート：読み上げの停止とアプリの音声のミュートは、コントロールパネル、設定画面、ホットキーのどれからでもできます。
- 定型文（実験的機能）：「設定」→「実験的機能」で「定型文」をオンにすると、登録しておいた8つまでの文を、それぞれのホットキーで送って読み上げます。読み上げの代わりに、用意した音声ファイル（WAV）を流すこともできます。
- 認識した文を送る前に確かめる（ベータ）：「設定」→「音声認識（ASR）」の「認識した文を送る前に確かめる」をオンにすると、マイクで認識した文は送られずに、コントロールパネルの入力欄に入ります。聞き違えた文は送る前に直すか、送らずにおけます。

#### 見えの支援

- チャット読み取り（OCR）：VRChatのチャットの吹き出しの文字を読み取り、翻訳して、VRの字幕（複数行）とOBSブラウザソースに出します。吹き出しの小さな文字を好きな大きさで読めます。読み取った文の読み上げはできません。
- 文字の大きさと書体
  - アプリのウィンドウ：「設定」→「デザイン」で、UIサイズ（40〜200%）と使用フォントを選べます。
  - デスクトップの字幕：文字の大きさと、背景の濃さを変えられます。
  - VRの字幕：大きさと不透明度を変えられます。
  - OBSブラウザソース：文字の大きさ、色、縁取りを変えられます。
  - 「字幕の書体」で、VRの字幕の書体を選べます。デスクトップの字幕の書体は変えられません。
- テーマ：暗い配色の6つのテーマと、自分で選んだ2色のテーマがあります。

#### 表示するものを選ぶ

- 用途：設定の上のほうにある「用途」で、ASTAROTを使う場所（VR、デスクトップ、両方）と、何に使うかを選びます。設定画面には選んだ用途で使うページと項目だけが出ます。「字幕・読み取り支援」は同じ言語の相手の話を追うための用途です。音声認識、チャット読み取り、字幕、デバイスのページが出ます。用途を選んでも、機能のオンとオフは変わりません。隠れた項目も設定の検索で見つかります。
- 初期設定：新しく入れたときは、初期設定が最初にUIの言語、使う場所、何に使うかを尋ねます。選んだ内容に合う表示の設定は1つのチェックボックスで勧めます。たとえば大きな文字では、デスクトップの字幕が36px・不透明度80%、ウィンドウが120%になります。チェックは最初は入っていません。自分で入れなければ何も変わりません。

### アプリ自体の配慮

- キーボード：ボタン、スイッチ、入力欄、選択肢は、キーボードで操作できるように作っています。
  - Tabで移動します。フォーカスのある部品には、テーマの色の枠が付きます。
  - スライダーは矢印キーとHome、Endで動きます。Page UpとPage Downでは動きません。
  - 閉じた選択欄で上下の矢印キーを押すと、すぐに設定が変わります。先に候補を見るにはEnterかスペースで開きます。Escで閉じます。
  - ベータ版のメイン画面には、ワークフローのグラフが出ます。ノードの接続、大きさの変更、複製、削除は、マウスでもキーボードでもできます。名前の変更にはマウスが要ります。新しいノードを置くときも、ウィンドウの幅が620pxより広ければマウスが要ります。
- ホットキー：キーは「設定」→「ホットキー」で割り当てます。割り当てられるのは、ウィンドウの表示と非表示、小窓、読み上げの停止、ミュートと、翻訳・音声認識・TTS・ボイスチェンジャーのオンとオフです。最初からキーがあるのは小窓だけです。
  - 「ホットキー」か「定型文」のページを開いている間は、ホットキーは一時停止します。ベータ版で一時停止するのは、そのページのウィンドウにフォーカスがある間だけです。
  - WaylandのLinuxでホットキーを使えるのはベータ版だけです。デスクトップがホットキーの登録に対応している必要があります。
- スクリーンリーダー：部品の名前と状態をOSに伝え、状態の知らせを読み上げの対象にしています。スクリーンリーダーで最初から最後まで操作できるかは、まだ確かめていません。
- コントラスト：暗い背景に明るい文字の配色です。どのテーマでも、文字の色のコントラスト比が4.5:1以上（WCAGのAAの基準）あることを、テストで確かめています。すべての画面を確かめたわけではありません。
- 動きを減らす：OSで動きを減らす設定にすると（Windowsでは「アニメーション効果」をオフ）、アプリのアニメーションが止まります。
- 言語：画面の表示は英語と日本語です。

### 既知の制限

- デスクトップの字幕に相手の発言は出ません。0.9.0でもベータ版でも、出るのは自分のマイクで認識した文だけです。相手の発言はVRの字幕とOBSブラウザソースに出ます。
- デスクトップで過去の発言の一覧は見られません。字幕が消えた文は読み返せません。
- VRの中の表示（字幕とVR UI）は、スクリーンリーダーでは読めません。SteamVRに画像として渡しているためです。
- 0.9.0のVR UIに出るのは自分の声の最新の字幕で、スイッチはありません。0.10.0-beta.2の次のベータ版では、代わりにVRの中でワークフローをオンやオフにできます。パネルを開くには、両手にコントローラーが要ります。VRの中で文は入力できません。
- 0.9.0では、「認識した文を送る前に確かめる」をオフのままにしてください。オンにすると、止めた文が入力欄に入らないので、送れません。
- 字幕とチャット読み取りの精度は、マイク、周りの音、話し方、言語、選んだエンジンとモデルで変わります。誤りが出ることがあります。大事な内容は相手に確かめてください。
- 明るいテーマとハイコントラストのテーマはありません。OSのハイコントラスト（強制カラー）の表示にも対応していません。
- 動きを減らすスイッチはアプリの中にはありません。OSの設定に従います。
- すべての画面をキーボードだけで通して操作できるかは、まだ確かめ終えていません。

### 困ったときは

- 使い方はガイドと[SUPPORT.md](SUPPORT.md#困ったときは日本語)を見てください。
- この文書にある配慮が使えないときや、使いにくいところがあるときは、[不具合の報告](https://github.com/kein5/astarot/issues/new?template=bug_report.yml)か[機能の要望](https://github.com/kein5/astarot/issues/new?template=feature_request.yml)を出してください。タイトルに「accessibility」と入れてください。使っているもの（スクリーンリーダー、キーボードだけ、など）と、どこで困ったかを書いてもらえると助かります。
- 添付するものからは音声やチャットの本文などの個人情報を取り除いてください。詳しくは[SUPPORT.md](SUPPORT.md#困ったときは日本語)にあります。
