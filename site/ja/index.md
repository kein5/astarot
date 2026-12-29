---
pageType: home
titleSuffix: ノードベースの音声・翻訳・プラグイン対応アプリ
releasePill: ASTAROT 0.11.0 正式版 · Windows / Linux
releaseNote: 正式版はASTAROT 0.11.0です。
installLink: インストール方法
description: 音声認識・翻訳・テキスト読み上げ・声の変換・チャット読み取りをノードグラフでつなぎ、プラグインで広げられるデスクトップアプリASTAROTの使い方
hero:
  name: ASTAROT
  headline: 音声認識・翻訳・読み上げをノードでつなぐ
  tagline: 音声の入力から字幕や出力までの処理の流れを自分で組めるデスクトップアプリです。声の変換やチャット読み取り、プラグインにも対応します。主な用途はVRChatのボイスチャットで、通話や配信でも使えます。
  secondaryText: 最初の設定
  secondaryLink: /ja/guide/first-setup
  badges:
    - icon: local
      title: ローカル中心
      sub: 同意後にモデル取得
    - icon: vrchat
      title: VRChatが主用途
      sub: 通話・配信にも対応
    - icon: license
      title: MITライセンス
      sub: VRCT非公式派生
  windowTitle: ASTAROT — 既定のワークフロー
  windowVersion: "0.11.0"
  shot:
    src: /screenshots/ja/io-flow.webp
    alt: ASTAROTのノードグラフとインスペクター画面
  legendCaption: 入力から出力までカードの配線で制御します
  legendVoice: 声（音声）
  legendText: 文字（テキスト）
  legendSpeech: 読み上げ
flow:
  kicker: 声と文字の全体像
  title: マイクから出力まで、ノードでつなぐ流れ
  subtitle: 自分の声や入力文を相手へ届ける経路と、相手の声や画面の文字を字幕にする経路を1つの画面で組みます。
  linkText: 声と文字の流れを見る
  link: /ja/guide/how-it-works
  diagramTitle: 既定ワークフローの構成図（0.11.0）
  legendVoice: 声（音声）
  legendText: 文字（テキスト）
  legendSpeech: 読み上げ音声
  legendHoverHint: ノードに合わせると接続経路を強調します
  points:
    - icon: merge
      title: 同じ翻訳へ複数入力を合流
      sub: マイクとテキスト入力を1つの翻訳ノードへ接続
    - icon: toggle
      title: 送信と読み上げを個別にオン・オフ
      sub: 自分の声を届けつつ訳文だけ送信できます
    - icon: presets
      title: 用途ごとのワークフローを保存
      sub: サイドバーやSteamVR手首ランチャーで切り替え
pillars:
  kicker: 基本のワークフロー
  title: 使う場面に合わせて選べる主な機能
  subtitle: 必要なノードだけを選んで動かせます。
  linkText: やりたいことから探す
  link: /ja/guide/tasks
  items:
    - id: captions
      meta: ASR · 翻訳 · OCR
      title: 話す・聞く・画面の文字を字幕に
      details: 同梱のspeech.cppや外部APIでマイク・スピーカー音声と画面上のチャットを文字にし、翻訳して字幕へ出します。
      screenshot:
        src: /screenshots/ja/captions-on-screen.webp
        alt: リアルタイム字幕のノードと表示
      links:
        - text: 音声認識
          link: /ja/features/transcription
        - text: 翻訳
          link: /ja/features/translation
        - text: OCR
          link: /ja/features/chat-reading
    - id: voice
      meta: TTS · RVC · 仮想マイク
      title: テキストを読み上げ、声を変える
      details: 同梱のspeech.cppやVOICEVOX・外部TTSエンジンでの読み上げと、RVCで変換した声を仮想マイクから届けます。
      links:
        - text: テキスト読み上げ
          link: /ja/features/tts
        - text: ボイスチェンジャー
          link: /ja/features/voice-conversion
    - id: destinations
      meta: VR · デスクトップ · CLI
      title: VRChatを主軸にデスクトップでも
      details: SteamVR手首ランチャーに加え、通話やOBS配信、音声タイピング、CLI操作にも対応します。
      links:
        - text: 字幕とVR
          link: /ja/features/vr
        - text: OBSとWebSocket
          link: /ja/features/integrations
        - text: CLI
          link: /ja/features/cli
plugins:
  kicker: プラグイン拡張
  title: 足りない処理はプラグインノードで差し込む
  subtitle: 音声・テキスト・画面領域・常駐イベントの各箇所へ、外部プログラムをノードとして追加できます。
  linkText: プラグインの使い方
  link: /ja/features/plugins
  bannerTitle: ワークフローへの差し込みポイント
  bannerMeta: 点線枠の位置に外部プログラムをノードとして追加（最大4段の直列接続）
  items:
    - id: tts
      tag: 音声出力
      title: 手持ちの音声エンジンでの読み上げ
      details: 普段使う読み上げソフトや独自TTSをつなぎ、好みの声で読み上げます。
    - id: replace
      tag: テキスト
      title: 言葉の置き換え
      details: 固有名詞の補正、伏せ字、定型句の展開を翻訳前後で処理します。
    - id: mic-eq
      tag: 音声入力
      title: マイクの音作り
      details: ノイズ抑制やイコライザーを認識前のマイク経路へ挟みます。
    - id: voice-fx
      tag: 音声加工
      title: 声の加工
      details: ピッチ変更やエフェクトなどRVC以外の音声加工を足せます。
    - id: screen-region
      tag: 画面領域
      title: 画面の一部の読み上げ
      details: 指定したウィンドウ領域の文字を読み取り、字幕や読み上げの入力として使います。
    - id: custom-model
      tag: モデル
      title: 独自モデルの差し込み
      details: 標準カタログ外の音声認識モデルや変換モデルを外部ワーカーとして配線します。
    - id: resident
      tag: 常駐
      title: 常駐型の小さな自動化
      details: 会話の区切りやトレイ・VRランチャー操作をきっかけに外部通知や定型処理を実行します。
  trustText: プラグインはお使いのアカウントの権限で動作し、ファイルやネットワークにもアクセスできます。登録時に権限を確認したうえで、信頼できるプログラムだけを組み込んでください。
  trustLinkText: プライバシーと権限
  trustLink: /ja/guide/privacy
onboarding:
  kicker: はじめ方と安心の設計
  title: 3ステップで始めて、確認したものだけを動かす
  linkText: 動作環境と対応OS
  link: /ja/guide/requirements
  steps:
    - step: 1
      label: 手順1
      title: OSに合う形式でインストール
      details: MITライセンスのオープンソースとしてWindowsとLinux向けに配布しています。
    - step: 2
      label: 手順2
      title: 同意したモデルだけを取得
      details: 初期パッケージにモデルは入れず、提供元・ライセンス・容量を確認してから取得します。
    - step: 3
      label: 手順3
      title: 経路をオンにして使い始める
      details: 会話の文章や音声は利用統計へ送らず、外部APIの送信有無も画面で管理できます。
  closingTitle: ASTAROT 0.11.0を試す
  closingText: 動作環境の確認から初期設定まで、日本語と英語のガイドで手順を追えます。
  closingSecondaryText: やりたいことから探す
  closingSecondaryLink: /ja/guide/tasks
---
