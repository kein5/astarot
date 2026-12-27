# Avatar Link

ASTAROT Avatar Link（`io.github.kein5.astarot-avatar-link`）は、VPMで配布するPC向けVRChatアバター用のUnityパッケージです。既存のメニューやパラメーター、アニメーターコントローラーを編集せずに状態バッジと定型文用のExpression Menuを組み込めます。

このパッケージもASTAROTのアバター連携機能も試験段階です。パッケージはMITライセンスで[GitHub](https://github.com/kein5/astarot-avatar-link)に公開しています。

## VPMリポジトリを追加する

VRChat Creator Companion（VCC）またはALCOMにリポジトリを追加します。方法は2つあります。

1. [VPMリスティング](https://kein5.github.io/astarot-avatar-link/)を開いて「Add to VCC」を押します。
2. またはVCCやALCOMで「Settings」→「Packages」→「Add Repository」を開き、下のURLを入力します。

```text
https://kein5.github.io/astarot-avatar-link/index.json
```

## アバターのプロジェクトにパッケージを入れる

1. VCCまたはALCOMで、アバターのプロジェクトの管理画面を開きます。
2. パッケージの一覧から「ASTAROT Avatar Link」を追加します。

Modular AvatarやNDMFなどの依存パッケージが足りないときは、VCCが自動で追加します。

::: details VCCを使わずに手動で導入する
1. [必要なバージョン](#必要なバージョン)の表にあるバージョンのVRChat Avatars SDK、Modular Avatar、NDMFを入れます。
2. [Releases](https://github.com/kein5/astarot-avatar-link/releases)から`io.github.kein5.astarot-avatar-link-<version>.zip`をダウンロードします。
3. Unityプロジェクトの`Packages/io.github.kein5.astarot-avatar-link/`に展開します。そのフォルダーの直下に`package.json`があることを確かめます。
:::

## アバターに組み込む

1. Unityでアバターのプロジェクトを開きます。
2. `ASTAROT Avatar Link.prefab`をアバターのルートの子として置きます。`Packages/ASTAROT Avatar Link/Runtime`からアバターのルートへドラッグします。Hierarchyでアバターかその子の上でマウスの右ボタンを押し、「ASTAROT Avatar Link」→「Add to Avatar」を選ぶこともできます。
3. 必要に応じてバッジの位置を調整し、いつもどおりアバターをアップロードします。

既存のメニューやパラメーター、アニメーターコントローラーはそのまま残せます。ビルド時にModular AvatarがパラメーターとExpression Menu、FXレイヤーを追加し、アンカーをアバターのボーンへ移します。

Prefabのルートを選ぶと、「ASTAROT Avatar Link Badges」コンポーネントに2つの設定があります。

「Place automatically」（既定でオン）はHumanoidリグのボーンとビューポジションから頭の上、胸、左の手首の位置を決めます。大きさもアバターの身長に合わせて調整します。「Size」はその大きさに掛ける倍率です。

手動で配置するときは「Place automatically」をオフにします。`Anchors`の下にある`Above head anchor`、`Chest anchor`、`Left wrist anchor`を動かしてください。

このPrefabを入れたアバターを初めてアップロードしたら、VRChatのAction Menu → Options → OSCでOSCをオンにします。同じメニューで「Reset Config」を選び、新しいパラメーターを読み込ませます。

## ASTAROTを設定する

ハートビートとTTS再生中バッジ、ワークフローの定型文はオンかつ同意済みの「アバター連携」ノードがあるワークフローを適用している間だけ動きます。

1. 「設定」→「実験的機能」を開き、「アバターのパラメーターと連携する」をオンにします。最初はオフです。
2. バッジを出すときは「アプリの状態を送る」をオンのままにします。Expression Menuから定型文を送るときとアバターのトグルを使うときは「アバターのトグルでASTAROTを操作する」もオンのままにします。パラメーター名はPrefabと合わせるため既定のままにします。
3. 経路グラフでワークフローを開きます（[入力と出力](./io-flow)）。既定のワークフローを使っているときは先に「複製して編集」を押します。
4. 「ノードを追加」を押し、「拡張」から「アバター連携」を選んでグラフに置きます。配線は不要です。
5. 「アバター連携」ノードをオンにします。最初はオフで、「オンにする前の確認」が出ます。OSCの送信先へアプリの状態を送ること、アバターのメニューからスイッチや言語の変更と定型文の送信ができることを確かめて同意します。
6. 定型文を使うときは「アバター連携」ノードを選び、「このワークフローの定型文」に最大32件の文を入れます。使わない番号は空欄にします。
7. ワークフローを保存し、「この経路を適用」かサイドバーのスイッチで適用します。

::: warning 定型文の送信には同意の取り直しが必要です
Expression Menuからの定型文送信が加わったため、「アバター連携」ノードの同意の内容が更新されました。以前のバージョンで同意済みのノードがあるワークフローや複製・取り込みをしたワークフローでは、ノードがオフで開き、オンに戻す前に改めて同意が必要です。
:::

ASTAROTは設定したOSCの送信先へ値を送ります。お使いのPCでVRChatを動かすときは既定の`127.0.0.1`のポート`9000`を使います。定型文やトグルを受け取るにはお使いのPCでVRChatを動かし、「設定」→「高度な設定」で「OSCQueryを使う」をオンにしてください。

## できること

### 状態バッジ

| バッジ | 表示する間 | パラメーター |
|---|---|---|
| 翻訳中（青、「文A」） | 翻訳がオンの間 | `ASTAROT/Translating` |
| 読み上げ中（橙、脈打つスピーカー） | テキスト読み上げが聞こえている間 | `ASTAROT/Speaking` |
| ボイスチェンジャー（紫、波の上の仮面） | ボイスチェンジャー（RVC）が動いている間 | `ASTAROT/RVC` |
| TTS再生中（青緑、吹き出し） | 合成音声の再生中（読み上げ中とは独立。`audio.tts`プラグインを含み録音の再生は除く） | `ASTAROT/TTS` |

カスタムシェーダーが有効なときはバッジの列が見る人のほうを向きます。並び順は固定です。VRChatのSafety設定でカスタムシェーダーが無効なときは、アバターの正面を向いた代替シェーダーで描画します。

### ハートビートが止まるとバッジが自動で消える

「アバター連携」ノードの動作中は、ASTAROTが約2秒ごとに`ASTAROT/Alive`（整数）の値を変えます。`ASTAROT/Alive`が初めて変わるまで、4つのバッジはすべて非表示です。

ASTAROTの停止や終了などで約10秒間変化が止まると、4つのバッジが自動で消えます。ハートビートが再開すると再び表示されます。「Show badges」と「Badge position」の設定はそのままです。

### Expression Menuと定型文の送信

Prefabを入れるとアバターのExpression Menuに「ASTAROT」サブメニューが加わります。

- 「Show badges」でバッジ列全体の表示と非表示を切り替えます（既定はオンで、アバターに保存されます）。
- 「Badge position」で表示場所を「Above head」（既定）、「Chest」、「Left wrist」から選びます（アバターに保存されます）。
- 「Phrases」には1ページ8件の全4ページ（1〜32番）のボタンがあります。押すと、実行中のワークフローの「アバター連携」ノードに登録した同じ番号の定型文がテキスト入力として送られます。

ボタンを離すと`ASTAROT/Phrase`が0に戻り、同じ番号を続けて押せます。定型文はワークフローごとに保存され、ワークフローをファイルに書き出すときは省かれます。文面はASTAROT側で変えられ、アバターを再アップロードする必要はありません。

## 必要なバージョン

ハートビート、TTS再生中バッジ、Expression Menuの定型文はASTAROT 0.11.0以降とASTAROT Avatar Link 0.11.0以降の組み合わせで動きます。

::: warning 0.11.0より前のASTAROTを使う場合
0.11.0より前のASTAROTは`ASTAROT/Alive`を送りません。Avatar Link 0.11.0以降と組み合わせるとバッジは表示されません。
:::

### アバターとUnityの要件

| 項目 | バージョン・条件 |
|---|---|
| VRChatアバター | PC向けのみ（AndroidとiOSは未対応）。自動配置にはHumanoidリグが必要です。 |
| Unity | 2022.3（開発環境は2022.3.22f1で確認） |
| VRChat Avatars SDK | `>=3.10.6` |
| [Modular Avatar](https://modular-avatar.nadena.dev/) | `>=1.18.7 <2.0.0-a` |
| NDMF | `>=1.14.8 <2.0.0-a` |
| 同期パラメーター | 21ビット（`ASTAROT/Phrase`はローカル専用） |

## パラメーターの詳細

パラメーターの一覧や名前の変更、おしゃべりAIの代理会話バッジ（`ASTAROT/Proxy`）は[アバターのパラメーター](./avatar-parameters)にあります。アバターのトグルによるスイッチや言語の切り替えとOSCの困ったときも同じページで確認できます。
