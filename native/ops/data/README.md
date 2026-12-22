# Data for the speech.cpp models

[日本語版](#speechcpp-のモデルのデータ日本語版)

`src/downloads/speechcpp.rs` reads this data with `include_str!`. The speech recognition entries of the download catalog and the information for comparing models (`profile`) are made from it.

## `speechcpp_models.json`

This is a copy of speech.cpp's catalog (`speech models --json`), written by `tools/speechcpp_models.py`. Do not edit it by hand. Run the tool again with the bundled version of speech.cpp (`tools/speechcpp-bundle-artifacts.json`).

```sh
python tools/speechcpp_models.py --speech <the speech executable of the bundled version>
python tools/speechcpp_models.py --check   # check that the file is still in the form the tool wrote
```

Values that differ between PCs (where a file is and whether it has been downloaded) are left out.

A name whose repository and files (kind, file name, size, SHA-256) are the same as in the present copy keeps the `revision` of the present copy. speech.cpp moves `revision` forward even when only the model card changed (in 0.11.4, for six recognition models). The app puts downloaded files in `<root>/<id>/<revision>/`, so a changed `revision` would make a model already on the PC look missing. The license review also rests on the model card of the pinned version. A name whose files changed takes speech.cpp's `revision`.

## `speechcpp_asr.json`

This file holds only what speech.cpp's catalog does not have. It is written by hand.

- `offers`: the names ASTAROT offers as speech recognition models, and the review of their licenses (`docs/internals/licensing.md`, `licenses/speechcpp-models/NOTICE.md`). Each item in `licenses` is a path in the repository at the pinned version or a fixed URL.
- `id_prefixes`: the start of the ids of entries that are older than this table (`haas-ja-v1.0` is `haas-ja-q8`, for example). They let the app find files it downloaded earlier in `<root>/<id>/<revision>/`. For the other names, the id is made from the name (`qwen3-asr-06b`).
- `tiers`: the limits that decide the `tier` of a `profile` from the measured peak memory in bytes. Up to 1.5 GiB is `light`, up to 4 GiB is `medium`, and anything above is `heavy`.
- `stronger`: for each recommended model, the names measured to be more accurate than it, the most accurate first (#517). For recognition models, the key is a name speech.cpp recommends, and the list holds the names that the model card of the pinned version measured as more accurate on the same test set. All of them are in `offers`. For voices, the key is the name the first setup recommends for a language, and the list holds the names that made fewer reading errors in the bundled speech.cpp's own measurements (decision of 2026-12-11, PR #2135). All of them are in `profiles` and are in the catalog under the same text to speech profile. In both cases, a listed name handles every language of the original model. The catalog puts the list in `profile.stronger` of the row for the file a name downloads first, and the UI recommends those that can run on the user's PC. The UI looks a name up by `profile.name`. The figures behind the list are in `docs/internals/model-downloads.md`.
- `talk_ai`: for each language, the name of the recognition model recommended for the proxy conversation of Talk AI (decision of 2026-12-04, PR #1800). A proxy conversation hears the people around through the speech recognition of Listening, so its section in the UI shows whether the Listening model is this one. The name is in `offers` and handles the language. The catalog puts the languages in `profile.talk_ai` of the row for the file the name downloads first. The recommendations of the first setup and of each input do not change. The figures behind it are in `docs/internals/model-downloads.md`.
- `profiles`: what users compare before they choose, keyed by speech.cpp's name. The catalog puts this name in `profile.name`.
  - `summary`: the key of a short description (`model_downloads.summary.<key>` in `locales/`).
  - `memory`: the peak memory for each kind of file. The model card of the pinned version ("Memory" in its README.md) measured it on the device in `memory_measured_on`. In the model cards, GB is decimal and GiB is binary.
  - `cpu`: `slow` is a model that ASTAROT measured on the CPU and that works but lags by a few seconds (`docs/internals/model-downloads.md`, 2026-11-16). `practical` is one that speech.cpp itself runs on the CPU. `impractical` is one that was measured on the CPU and whose voice breaks up or starts a few seconds late (text to speech models, i7-1255U, 2026-11-16). `unverified` is everything else.
  - `gpu`: `recommended` or `not_needed`.
  - `id`, `ids`: the entries for VAD and speaker separation have ids fixed in the model catalog (`native/model-catalog`), in `id`. The text to speech entries are fixed in the model catalog too, and each of the files of one name has its own id (`ids` maps the kind of file to its id).
  - `recommended_for`: the languages to use in place of speech.cpp's starting languages. Japanese is read with Irodori-TTS and other languages with Qwen3-TTS (the text to speech profiles `japanese` and `multilingual`). As with the starting languages, only the file speech.cpp downloads first gets them.

The Python backend ([`src-python/models/model_downloads/speechcpp_asr.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/speechcpp_asr.py) and [`speechcpp_models.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/speechcpp_models.py)) read the same files. They were removed with the backend in 0.6.0 (#285).

## `translation_models.json`

These are the entries for downloading local translation models (folders for `native/translate-onnx`). `translation_models` in `src/downloads/catalog.rs` reads them and adds them at the end of the catalog. The target is `translation`, and it is not written in the file. The default `notice` is also `translation` and is not written. Only an entry with a confirmation text of its own has a `notice`, and only with a name in `TRANSLATION_NOTICES` of `catalog.rs`: `translation_nllb_600m` and `translation_nllb_1_3b` for NLLB, and `translation_m2m100_1_2b` for M2M100 1.2B. The int8 forms of M2M100 418M and NLLB-200 distilled 600M were added on 2026-11-19, that of NLLB-200 distilled 1.3B on 2026-11-21 and that of M2M100 1.2B on 2026-12-03.

Entries are not written by hand. Make them from the pinned version of the published repository with `tools/translation_onnx/publish.py catalog --write` (with `--notice <name>` for a text of their own). Before it writes, the tool compares the size and the SHA-256 of the published files with the folder's `manifest.json`.

- `id`: `<model>-onnx-<form>` in lower case, with `_` and `.` turned into `-` (`m2m100-418m-onnx-int8`). The core decides the built-in model and its form from this id (`catalog_id` in `controller/translation_onnx.rs`).
- `artifacts`: `manifest.json` and every file in the manifest. The roles are `manifest`, `encoder`, `decoder`, `tokenizer`, `vocabulary`, `weights` (`vocabulary.data`) and `data` (the `.onnx_data` of a graph over 2 GB, one for each graph).
- `licenses`: the model card of the pinned version, with `LICENSE` for MIT or Creative Commons' explanatory page for CC-BY-NC-4.0.

When you add or change an entry, raise `CATALOG_VERSION` in `catalog.rs`. The test that compared this with a copy of the Python catalog was retired in 0.6.0 (#746).

---

# speech.cpp のモデルのデータ（日本語版）

`src/downloads/speechcpp.rs` が `include_str!` で読み込むデータです。モデル取得のカタログの音声認識の項目と、各モデルの比べるための情報（`profile`）をここから作ります。

## `speechcpp_models.json`

speech.cpp のカタログ（`speech models --json`）の写しです。`tools/speechcpp_models.py` が書きます。手で直さないでください。同梱する speech.cpp の版（`tools/speechcpp-bundle-artifacts.json`）でツールを実行し直します。

```sh
python tools/speechcpp_models.py --speech <同梱する版の speech の実行ファイル>
python tools/speechcpp_models.py --check   # ツールが書いた形のままかを確かめる
```

PC によって変わる値（ファイルの場所と取得済みかどうか）は入れません。

リポジトリとファイル（種類、ファイル名、大きさ、SHA-256）が今の写しと同じ名前は、今の写しの `revision` を残します。speech.cpp はモデルカードだけを変えたときも `revision` を進めます（0.11.4 では認識モデル 6 つ）。アプリは取得したファイルを `<root>/<id>/<revision>/` に置くので、`revision` が変わると PC にあるモデルが無いように見えます。ライセンスの審査も、固定した版のモデルカードにもとづいています。ファイルが変わった名前は、speech.cpp の `revision` になります。

## `speechcpp_asr.json`

speech.cpp のカタログにないことだけを書きます。手で書くデータです。

- `offers`: ASTAROT が音声認識のモデルとして出す名前と、そのライセンスの審査です（`docs/internals/licensing.md`、`licenses/speechcpp-models/NOTICE.md`）。`licenses` の各項目は、固定した版のリポジトリの中のパスか、決まった URL です。
- `id_prefixes`: この表より前からある項目の id の頭です（`haas-ja-v1.0` は `haas-ja-q8` など）。前に取得したファイルを `<root>/<id>/<revision>/` で見つけ直すためのものです。ほかの名前は名前から作ります（`qwen3-asr-06b`）。
- `tiers`: `profile` の `tier` を、計ったメモリーの最大値（バイト）から決める境目です。1.5 GiB までが `light`、4 GiB までが `medium`、それより上が `heavy` です。
- `stronger`: 勧めるモデルの名前ごとに、それより正確と測った名前を、正確なものから並べます（#517）。認識モデルは、speech.cpp が勧める名前に、固定した版のモデルカードが同じ試験セットでそれより正確と測った名前を挙げます。どれも `offers` にあります。声は、初期設定が言語に勧める名前に、同梱する版の speech.cpp 自身の測定で読み誤りが少なかった名前を挙げます（2026-12-11 の決定、PR #2135）。どれも `profiles` にあり、同じ読み上げのプロファイルのカタログに載る名前です。どちらも、元のモデルの言語をすべて扱う名前です。カタログは、名前が最初に取得するファイルの行の `profile.stronger` に載せ、画面はそのうちお使いのPCで使えるものを勧めます。画面は名前を `profile.name` で探します。根拠の値は `docs/internals/model-downloads.md` にあります。
- `talk_ai`: 言語ごとに、おしゃべりAIの代理会話に勧める認識モデルの名前です（2026-12-04 の決定、PR #1800）。代理会話は聞き取りの音声認識で周りの人の声を聞くので、画面は代理会話の節で、聞き取りのモデルがこれかどうかを示します。`offers` にあり、その言語を扱う名前です。カタログは、名前が最初に取得するファイルの行の `profile.talk_ai` に言語を載せます。初期設定や入力ごとの勧めは変えません。根拠の値は `docs/internals/model-downloads.md` にあります。
- `profiles`: 利用者が選ぶ前に比べる情報で、キーは speech.cpp の名前です。カタログは、この名前を `profile.name` に載せます。
  - `summary`: 短い説明の文言のキーです（`locales/` の `model_downloads.summary.<key>`）。
  - `memory`: ファイルの種類ごとのメモリーの最大値です。固定した版のモデルカード（README.md の「Memory」）が `memory_measured_on` の機器で計った値です。モデルカードの GB は 10 進、GiB は 2 進です。
  - `cpu`: `slow` は ASTAROT が CPU で計り、動くが数秒遅れるもの（`docs/internals/model-downloads.md`、2026-11-16）。`practical` は speech.cpp 自体が CPU で動かすもの。`impractical` は CPU で計り、声が途切れるか数秒遅れて始まるもの（読み上げのモデル、i7-1255U、2026-11-16）。`unverified` はそれ以外です。
  - `gpu`: `recommended` か `not_needed` です。
  - `id`、`ids`: VAD と話者の分離の項目はモデルカタログ（`native/model-catalog`）で id を固定しています（`id`）。読み上げの項目もモデルカタログで固定し、1 つの名前の複数のファイルにそれぞれの id があります（`ids` はファイルの種類から id への表）。
  - `recommended_for`: speech.cpp の開始の言語の代わりに使う言語です。日本語は Irodori-TTS、ほかの言語は Qwen3-TTS で読むためです（読み上げの `japanese` と `multilingual` のプロファイル）。開始の言語と同じく、speech.cpp が最初に取得するファイルにだけ付けます。

Python のバックエンド（[`src-python/models/model_downloads/speechcpp_asr.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/speechcpp_asr.py)、[`speechcpp_models.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/speechcpp_models.py)）も同じファイルを読んでいました。0.6.0 でバックエンドと一緒に消しました（#285）。

## `translation_models.json`

ローカル翻訳のモデル（`native/translate-onnx` のフォルダ）を取得する項目です。`src/downloads/catalog.rs` の `translation_models` が読み、カタログの末尾に足します。対象は `translation` で、ファイルには書きません。`notice` も既定は `translation` で書きませんが、モデルごとの確認の文面を使う項目だけは `notice` を書きます（`catalog.rs` の `TRANSLATION_NOTICES` にある名前だけ。NLLB の `translation_nllb_600m` と `translation_nllb_1_3b`、M2M100 1.2B の `translation_m2m100_1_2b`）。2026-11-19 に M2M100 418M と NLLB-200 distilled 600M の int8 を、2026-11-21 に NLLB-200 distilled 1.3B の int8 を、2026-12-03 に M2M100 1.2B の int8 を載せました。

項目は手で書かず、公開したリポジトリの固定した版から `tools/translation_onnx/publish.py catalog --write` で作ります（文面を変えるときは `--notice <名前>`）。道具は、公開されたファイルの大きさと SHA-256 をフォルダの `manifest.json` と照らし合わせてから書きます。

- `id`: `<モデル>-onnx-<形>` を小文字にし、`_` と `.` を `-` にしたものです（`m2m100-418m-onnx-int8`）。中核はこの id から組み込みのモデルと形を決めます（`controller/translation_onnx.rs` の `catalog_id`）。
- `artifacts`: `manifest.json` と、マニフェストにあるすべてのファイルです。役割は `manifest`、`encoder`、`decoder`、`tokenizer`、`vocabulary`、`weights`（`vocabulary.data`）、`data`（2 GB を超えるグラフの `.onnx_data`。グラフごとに 1 つ）です。
- `licenses`: 固定した版のモデルカードと、MIT なら `LICENSE`、CC-BY-NC-4.0 なら Creative Commons の説明のページです。

項目を足したり変えたりしたら、`catalog.rs` の `CATALOG_VERSION` を上げます。Python のカタログの写しと比べる試験は、0.6.0 で引退させました（#746）。
