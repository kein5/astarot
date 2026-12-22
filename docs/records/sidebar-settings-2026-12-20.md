# Where searchable settings belong (2026-12-20)

[日本語版](#検索できる設定項目の配置案2026-12-20日本語版)

> **Status.** This proposal was not carried out: no editor moved to the node details because of this table. On 2026-12-22 another approach was decided. Common settings keep their editors, and a node can hold its own value for some main settings, such as its device or its pitch ([#2556](https://github.com/kein5/astarot/pull/2556)). The table stays as a classification of the settings at that date.

The sidebar review covered 161 settings. We propose keeping 80 in Settings and moving 81 to node details. We found no candidates for removal. **Every row has the same status.** We classified the item and kept its current editor and search destination.

## How we classified the entries

We took the ID, page and section from each of the 195 `entry` calls in [the settings search index](../../native/ui/src/settings_frame/search.rs) at `8b25025a7`. We excluded the 34 entries on five app-wide pages. These were `AboutVrct` (1), `Appearance` (12), `ExperimentalFeatures` (4), `Hotkeys` (13) and `Updater` (4). We checked that each remaining ID occurs once with its original page and section. The table contains identifiers only, with no user values.

We kept shared credentials, connections, installation and app controls in Settings. We assigned choices specific to a route to the node that uses them. For example, the translation service key stays in Settings while the model choice goes to the translation node. The page and section columns use the Rust names.

## What we checked and what remains

The sidebar opens common settings. The existing [settings frame](../../native/ui/src/settings_frame.rs) filters results and opens the selected entry. In a 640 × 740 offscreen test we opened common settings, searched in Japanese and used Down and Enter to reach `transcription.engine`. The setup card also links directly to the engine and to speech recognition and translation downloads. The graph search layout change applies to adding nodes.

> **Correction (2026-12-21).** The graph search in `8b25025a7` finds an existing node and opens its details. Adding a node uses a separate dialog. The inventory below covers the original 161 settings. The index at `240704988` also includes `resources.graph`, bringing the total before exclusions to 196.

We still need to check navigation for all entries under different visibility conditions. Before moving an editor, verify its proposed location. Move the editor and update its search target together so the value has a single editor.

## Inventory

| ID | Current page | Current section | Proposed location | Reason |
|---|---|---|---|---|
| `translation.model` | `Translation` | `TRANSLATION_LOCAL` | Node / Translation | Translation device, model or behavior for this route |
| `translation.downloads` | `Translation` | `TRANSLATION_LOCAL` | Settings | App-wide installation, startup or controls |
| `translation.instructions` | `Translation` | `TRANSLATION` | Node / Translation | Translation device, model or behavior for this route |
| `translation.compute_device` | `Translation` | `TRANSLATION` | Node / Translation | Translation device, model or behavior for this route |
| `translation.compute_type` | `Translation` | `TRANSLATION` | Node / Translation | Translation device, model or behavior for this route |
| `translation.deepl_auth_key` | `Translation` | `TRANSLATION_API` | Settings | Routes share credentials or endpoints |
| `translation.google_cloud_auth_key` | `Translation` | `TRANSLATION_API` | Settings | Routes share credentials or endpoints |
| `translation.papago_client_id` | `Translation` | `TRANSLATION_API` | Settings | Routes share credentials or endpoints |
| `translation.papago_auth_key` | `Translation` | `TRANSLATION_API` | Settings | Routes share credentials or endpoints |
| `translation.plamo_auth_key` | `Translation` | `TRANSLATION_API` | Settings | Routes share credentials or endpoints |
| `translation.select_plamo_model` | `Translation` | `TRANSLATION_API` | Node / Translation | Translation device, model or behavior for this route |
| `translation.gemini_auth_key` | `Translation` | `TRANSLATION_API` | Settings | Routes share credentials or endpoints |
| `translation.select_gemini_model` | `Translation` | `TRANSLATION_API` | Node / Translation | Translation device, model or behavior for this route |
| `translation.openai_auth_key` | `Translation` | `TRANSLATION_API` | Settings | Routes share credentials or endpoints |
| `translation.select_openai_model` | `Translation` | `TRANSLATION_API` | Node / Translation | Translation device, model or behavior for this route |
| `translation.groq_auth_key` | `Translation` | `TRANSLATION_API` | Settings | Routes share credentials or endpoints |
| `translation.select_groq_model` | `Translation` | `TRANSLATION_API` | Node / Translation | Translation device, model or behavior for this route |
| `translation.openrouter_auth_key` | `Translation` | `TRANSLATION_API` | Settings | Routes share credentials or endpoints |
| `translation.select_openrouter_model` | `Translation` | `TRANSLATION_API` | Node / Translation | Translation device, model or behavior for this route |
| `translation.lmstudio_url` | `Translation` | `TRANSLATION_SERVERS` | Settings | Routes share credentials or endpoints |
| `translation.lmstudio_connection` | `Translation` | `TRANSLATION_SERVERS` | Settings | Routes share credentials or endpoints |
| `translation.select_lmstudio_model` | `Translation` | `TRANSLATION_SERVERS` | Node / Translation | Translation device, model or behavior for this route |
| `translation.ollama_url` | `Translation` | `TRANSLATION_SERVERS` | Settings | Routes share credentials or endpoints |
| `translation.ollama_connection` | `Translation` | `TRANSLATION_SERVERS` | Settings | Routes share credentials or endpoints |
| `translation.select_ollama_model` | `Translation` | `TRANSLATION_SERVERS` | Node / Translation | Translation device, model or behavior for this route |
| `translation.openai_compatible_url` | `Translation` | `TRANSLATION_SERVERS` | Settings | Routes share credentials or endpoints |
| `translation.openai_compatible_auth_key` | `Translation` | `TRANSLATION_SERVERS` | Settings | Routes share credentials or endpoints |
| `translation.select_openai_compatible_model` | `Translation` | `TRANSLATION_SERVERS` | Node / Translation | Translation device, model or behavior for this route |
| `translation.temperature` | `Translation` | `TRANSLATION_LLM` | Node / Translation | Translation device, model or behavior for this route |
| `voice_route.start_stop` | `Transcription` | `VOICE_ROUTE` | Settings | App-wide installation, startup or controls |
| `voice_route.auto_mic_select` | `Transcription` | `VOICE_ROUTE` | Settings | App-wide installation, startup or controls |
| `voice_route.microphone` | `Transcription` | `VOICE_ROUTE` | Node / Input and output | Input and output device, model or behavior for this route |
| `voice_route.outputs` | `Transcription` | `VOICE_ROUTE` | Node / Input and output | Input and output device, model or behavior for this route |
| `transcription.engine` | `Transcription` | `TRANSCRIPTION_ENGINE` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.server` | `Transcription` | `TRANSCRIPTION_LOCAL` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.mic_model` | `Transcription` | `TRANSCRIPTION_LOCAL` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.listening_model` | `Transcription` | `TRANSCRIPTION_LOCAL` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.downloads` | `Transcription` | `TRANSCRIPTION_LOCAL` | Settings | App-wide installation, startup or controls |
| `transcription.groq_whisper_auth_key` | `Transcription` | `TRANSCRIPTION_API` | Settings | Routes share credentials or endpoints |
| `transcription.select_groq_whisper_model` | `Transcription` | `TRANSCRIPTION_API` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.openai_whisper_auth_key` | `Transcription` | `TRANSCRIPTION_API` | Settings | Routes share credentials or endpoints |
| `transcription.select_openai_whisper_model` | `Transcription` | `TRANSCRIPTION_API` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.deepgram_auth_key` | `Transcription` | `TRANSCRIPTION_API` | Settings | Routes share credentials or endpoints |
| `transcription.select_deepgram_model` | `Transcription` | `TRANSCRIPTION_API` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.custom_whisper_url` | `Transcription` | `TRANSCRIPTION_API` | Settings | Routes share credentials or endpoints |
| `transcription.custom_whisper_auth_key` | `Transcription` | `TRANSCRIPTION_API` | Settings | Routes share credentials or endpoints |
| `transcription.select_custom_whisper_model` | `Transcription` | `TRANSCRIPTION_API` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.mic_avg_logprob` | `Transcription` | `TRANSCRIPTION_FILTER` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.mic_no_speech_prob` | `Transcription` | `TRANSCRIPTION_FILTER` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.speaker_avg_logprob` | `Transcription` | `TRANSCRIPTION_FILTER` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.speaker_no_speech_prob` | `Transcription` | `TRANSCRIPTION_FILTER` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.mic_confirm_before_send` | `Transcription` | `TRANSCRIPTION_MIC` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.mic_word_filter` | `Transcription` | `TRANSCRIPTION_MIC` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.mic_record_timeout` | `Transcription` | `TRANSCRIPTION_MIC` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.mic_phrase_timeout` | `Transcription` | `TRANSCRIPTION_MIC` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.mic_max_phrases` | `Transcription` | `TRANSCRIPTION_MIC` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.speaker_record_timeout` | `Transcription` | `TRANSCRIPTION_SPEAKER` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.speaker_phrase_timeout` | `Transcription` | `TRANSCRIPTION_SPEAKER` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `transcription.speaker_max_phrases` | `Transcription` | `TRANSCRIPTION_SPEAKER` | Node / Speech recognition | Speech recognition device, model or behavior for this route |
| `vrchat.send_message_to_vrc` | `Vrchat` | `VRCHAT_CHATBOX` | Settings | Shared integration, permission, display or resource policy |
| `vrchat.send_only_translated_messages` | `Vrchat` | `VRCHAT_CHATBOX` | Node / Chat output | Outgoing messages and notifications |
| `vrchat.notification_vrc_sfx` | `Vrchat` | `VRCHAT_MORE` | Node / Chat output | Outgoing messages and notifications |
| `vrchat.send_received_message_to_vrc` | `Vrchat` | `VRCHAT_MORE` | Settings | Shared integration, permission, display or resource policy |
| `vrchat.vrc_mic_mute_sync` | `Vrchat` | `VRCHAT_MORE` | Settings | Shared integration, permission, display or resource policy |
| `vrchat.vrchat_presence_check` | `Vrchat` | `VRCHAT_MORE` | Settings | Shared integration, permission, display or resource policy |
| `vrchat.send_message_format` | `Vrchat` | `VRCHAT_FORMATS` | Node / Chat output | Outgoing messages and notifications |
| `vrchat.received_message_format` | `Vrchat` | `VRCHAT_FORMATS` | Node / Chat output | Outgoing messages and notifications |
| `vr.overlay_small_log` | `Vr` | `VR_CAPTIONS` | Settings | Shared integration, permission, display or resource policy |
| `vr.overlay_large_log` | `Vr` | `VR_CAPTIONS` | Settings | Shared integration, permission, display or resource policy |
| `vr.steamvr_auto_launch` | `Vr` | `VR_STEAMVR` | Settings | Shared integration, permission, display or resource policy |
| `vr.overlay_vr_panel` | `Vr` | `VR_PANEL` | Settings | Shared integration, permission, display or resource policy |
| `vr.reset_launcher` | `Vr` | `VR_PANEL` | Settings | Shared integration, permission, display or resource policy |
| `vr.overlay_look` | `Vr` | `VR_LOOK` | Settings | Shared integration, permission, display or resource policy |
| `vr.sample_text` | `Vr` | `VR_LOOK` | Settings | Shared integration, permission, display or resource policy |
| `vr.desktop_overlay` | `Vr` | `VR_DESKTOP` | Settings | Shared integration, permission, display or resource policy |
| `vr.desktop_overlay_position` | `Vr` | `VR_DESKTOP_LOOK` | Settings | Shared integration, permission, display or resource policy |
| `vr.desktop_overlay_font_size` | `Vr` | `VR_DESKTOP_LOOK` | Settings | Shared integration, permission, display or resource policy |
| `vr.desktop_overlay_display_duration` | `Vr` | `VR_DESKTOP_LOOK` | Settings | Shared integration, permission, display or resource policy |
| `vr.desktop_overlay_opacity` | `Vr` | `VR_DESKTOP_LOOK` | Settings | Shared integration, permission, display or resource policy |
| `vr.restore_default_settings` | `Vr` | `VR_LOOK` | Settings | Shared integration, permission, display or resource policy |
| `vr.overlay_show_only_translated_messages` | `Vr` | `VR_COMMON` | Settings | Shared integration, permission, display or resource policy |
| `vr.voice_typing_mode` | `Vr` | `VR_COMMON` | Settings | Shared integration, permission, display or resource policy |
| `vr.overlay_font_family` | `Vr` | `VR_FONT` | Settings | Shared integration, permission, display or resource policy |
| `voice_cable.guide` | `Tts` | `VIRTUAL_MIC` | Settings | App-wide installation, startup or controls |
| `tts.mode` | `Tts` | `TTS_MAIN` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.target_slot` | `Tts` | `TTS_MAIN` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.output_device` | `Tts` | `TTS_MAIN` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.engine` | `Tts` | `TTS_ENGINE` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.multilingual_server` | `Tts` | `TTS_ENGINE` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.multilingual_voice` | `Tts` | `TTS_ENGINE` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.japanese_model` | `Tts` | `TTS_ENGINE` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.multilingual_model` | `Tts` | `TTS_ENGINE` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.start_at_launch` | `Tts` | `TTS_LOCAL` | Settings | App-wide installation, startup or controls |
| `tts.downloads` | `Tts` | `TTS_LOCAL` | Settings | App-wide installation, startup or controls |
| `tts.monitor` | `Tts` | `TTS_MONITOR` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.monitor_device` | `Tts` | `TTS_MONITOR` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.monitor_volume` | `Tts` | `TTS_MONITOR` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.mic_mode` | `Tts` | `TTS_MIC` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.direct_policy` | `Tts` | `TTS_MIC` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `tts.conversion` | `Tts` | `TTS_MIC` | Node / Text to speech | Text to speech device, model or behavior for this route |
| `device.mic_host_device` | `Device` | `DEVICE_MIC` | Node / Audio devices | Audio devices device, model or behavior for this route |
| `device.speaker_device` | `Device` | `DEVICE_SPEAKER` | Node / Audio devices | Audio devices device, model or behavior for this route |
| `device.mic_sensitivity_mode` | `Device` | `DEVICE_MIC_SENSITIVITY` | Node / Audio devices | Audio devices device, model or behavior for this route |
| `device.mic_check_volume` | `Device` | `DEVICE_MIC_SENSITIVITY` | Node / Audio devices | Audio devices device, model or behavior for this route |
| `device.mic_threshold` | `Device` | `DEVICE_MIC_SENSITIVITY` | Node / Audio devices | Audio devices device, model or behavior for this route |
| `device.speaker_sensitivity_mode` | `Device` | `DEVICE_SPEAKER_SENSITIVITY` | Node / Audio devices | Audio devices device, model or behavior for this route |
| `device.speaker_check_volume` | `Device` | `DEVICE_SPEAKER_SENSITIVITY` | Node / Audio devices | Audio devices device, model or behavior for this route |
| `device.speaker_threshold` | `Device` | `DEVICE_SPEAKER_SENSITIVITY` | Node / Audio devices | Audio devices device, model or behavior for this route |
| `device.voice_route` | `Device` | `DEVICE_ROUTE` | Settings | App-wide installation, startup or controls |
| `device.voice_mute` | `Device` | `DEVICE_ROUTE` | Settings | App-wide installation, startup or controls |
| `rvc.rvc_runtime` | `Rvc` | `RVC` | Node / Voice conversion | Voice conversion device, model or behavior for this route |
| `rvc.rvc_model` | `Rvc` | `RVC` | Node / Voice conversion | Voice conversion device, model or behavior for this route |
| `rvc.rvc_index` | `Rvc` | `RVC` | Node / Voice conversion | Voice conversion device, model or behavior for this route |
| `rvc.rvc_pitch` | `Rvc` | `RVC` | Node / Voice conversion | Voice conversion device, model or behavior for this route |
| `rvc.rvc_index_rate` | `Rvc` | `RVC` | Node / Voice conversion | Voice conversion device, model or behavior for this route |
| `rvc.source` | `Rvc` | `RVC` | Node / Voice conversion | Voice conversion device, model or behavior for this route |
| `rvc.rvc_device` | `Rvc` | `RVC_WORKER` | Node / Voice conversion | Voice conversion device, model or behavior for this route |
| `rvc.rvc_threads` | `Rvc` | `RVC_WORKER` | Node / Voice conversion | Voice conversion device, model or behavior for this route |
| `rvc.rvc_highpass` | `Rvc` | `RVC_WORKER` | Node / Voice conversion | Voice conversion device, model or behavior for this route |
| `advanced.auto_export_message_logs` | `AdvancedSettings` | `ADVANCED_LOGS` | Settings | Shared integration, permission, display or resource policy |
| `advanced.message_logs_destination` | `AdvancedSettings` | `ADVANCED_LOGS` | Settings | Shared integration, permission, display or resource policy |
| `usage_data.send` | `AdvancedSettings` | `TELEMETRY` | Settings | Shared integration, permission, display or resource policy |
| `advanced.open_config_filepath` | `AdvancedSettings` | `ADVANCED_CONFIG_FILE` | Settings | Shared integration, permission, display or resource policy |
| `advanced.gpu_check` | `AdvancedSettings` | `ADVANCED_GPU_CHECK` | Settings | Shared integration, permission, display or resource policy |
| `advanced.osc_ip_address` | `AdvancedSettings` | `ADVANCED_OSC` | Settings | Shared integration, permission, display or resource policy |
| `advanced.osc_port` | `AdvancedSettings` | `ADVANCED_OSC` | Settings | Shared integration, permission, display or resource policy |
| `advanced.osc_query` | `AdvancedSettings` | `ADVANCED_OSC` | Settings | Shared integration, permission, display or resource policy |
| `advanced.enable_websocket` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | Settings | Shared integration, permission, display or resource policy |
| `advanced.websocket_host` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | Settings | Shared integration, permission, display or resource policy |
| `advanced.websocket_port` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | Settings | Shared integration, permission, display or resource policy |
| `advanced.websocket_tls_cert_file` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | Settings | Routes share credentials or endpoints |
| `advanced.websocket_tls_key_file` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | Settings | Routes share credentials or endpoints |
| `advanced.websocket_url` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | Settings | Routes share credentials or endpoints |
| `advanced.websocket_token` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | Settings | Routes share credentials or endpoints |
| `advanced.websocket_speaker_names` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | Settings | Shared integration, permission, display or resource policy |
| `advanced.enable_obs_browser_source` | `AdvancedSettings` | `ADVANCED_OBS` | Settings | Shared integration, permission, display or resource policy |
| `advanced.obs_browser_source_url` | `AdvancedSettings` | `ADVANCED_OBS` | Settings | Routes share credentials or endpoints |
| `advanced.obs_browser_source_port` | `AdvancedSettings` | `ADVANCED_OBS` | Settings | Shared integration, permission, display or resource policy |
| `advanced.obs_browser_source_max_messages` | `AdvancedSettings` | `ADVANCED_OBS` | Settings | Shared integration, permission, display or resource policy |
| `advanced.obs_browser_source_display_duration` | `AdvancedSettings` | `ADVANCED_OBS` | Settings | Shared integration, permission, display or resource policy |
| `advanced.obs_browser_source_fadeout_duration` | `AdvancedSettings` | `ADVANCED_OBS` | Settings | Shared integration, permission, display or resource policy |
| `advanced.obs_browser_source_font_size` | `AdvancedSettings` | `ADVANCED_OBS` | Settings | Shared integration, permission, display or resource policy |
| `advanced.obs_browser_source_font_color` | `AdvancedSettings` | `ADVANCED_OBS` | Settings | Shared integration, permission, display or resource policy |
| `advanced.obs_browser_source_font_outline_thickness` | `AdvancedSettings` | `ADVANCED_OBS` | Settings | Shared integration, permission, display or resource policy |
| `advanced.obs_browser_source_font_outline_color` | `AdvancedSettings` | `ADVANCED_OBS` | Settings | Shared integration, permission, display or resource policy |
| `advanced.rvc_block_ms` | `AdvancedSettings` | `ADVANCED_RVC` | Node / Voice conversion | Block size for voice conversion |
| `advanced.safe_mode` | `AdvancedSettings` | `ADVANCED_SAFE_MODE` | Settings | Shared integration, permission, display or resource policy |
| `advanced.resource_budget_deduction` | `AdvancedSettings` | `ADVANCED_SAFE_MODE` | Settings | Shared integration, permission, display or resource policy |
| `models.catalog` | `AdvancedSettings` | `MODEL_DOWNLOADS` | Settings | App-wide installation, startup or controls |
| `models.user_models` | `AdvancedSettings` | `USER_MODELS` | Settings | App-wide installation, startup or controls |
| `runtimes.catalog` | `AdvancedSettings` | `RUNTIME_SETUP` | Settings | App-wide installation, startup or controls |
| `ocr.status` | `Ocr` | `OCR_STATUS` | Node / Chat reading | Chat reading device, model or behavior for this route |
| `ocr.source_language` | `Ocr` | `OCR_STATUS` | Node / Chat reading | Chat reading device, model or behavior for this route |
| `ocr.models` | `Ocr` | `OCR_MODELS` | Node / Chat reading | Chat reading device, model or behavior for this route |
| `ocr.detector` | `Ocr` | `OCR_DETECTION` | Node / Chat reading | Chat reading device, model or behavior for this route |
| `ocr.region` | `Ocr` | `OCR_DETECTION` | Node / Chat reading | Chat reading device, model or behavior for this route |
| `ocr.chatbox_filter` | `Ocr` | `OCR_DETECTION` | Node / Chat reading | Chat reading device, model or behavior for this route |
| `ocr.window_title` | `Ocr` | `OCR_CAPTURE` | Node / Chat reading | Chat reading device, model or behavior for this route |
| `ocr.poll_interval_ms` | `Ocr` | `OCR_PERFORMANCE` | Node / Chat reading | Chat reading device, model or behavior for this route |
| `ocr.min_confidence` | `Ocr` | `OCR_PERFORMANCE` | Node / Chat reading | Chat reading device, model or behavior for this route |
| `ocr.bubble_min_text_length` | `Ocr` | `OCR_PERFORMANCE` | Node / Chat reading | Chat reading device, model or behavior for this route |

---

# 検索できる設定項目の配置案（2026-12-20）（日本語版）

> **状態。** この案は実施していません。この表をもとにノード詳細へ移した設定はありません。2026-12-22に、別の進め方に決まりました。「共通設定」の編集欄は残し、デバイスやピッチなどの主な設定は、ノードが自分の値を持てるようにします（[#2556](https://github.com/kein5/astarot/pull/2556)）。表は、この日付での設定の分類として残します。

サイドバーの見直しに合わせて161件を分類しました。設定に残す案は80件、ノード詳細へ移す案は81件です。削除候補はありません。

**全行とも分類まで済みました。** 編集する場所と検索結果からの移動先は変えていません。

## 分類の手順

[設定検索の一覧](../../native/ui/src/settings_frame/search.rs)（`8b25025a7`）で `entry` を呼ぶ195か所から、項目のIDとページと節を取り出しました。アプリ全体に関わる5ページの34件を除きました。

内訳は `AboutVrct` が1件、`Appearance` が12件、`ExperimentalFeatures` が4件です。`Hotkeys` は13件、`Updater` は4件です。残りのIDが表に1回ずつ現れ、ページと節が元の一覧と一致することを確認しました。

表にはコード上の識別子を使いました。利用者が入力した値は含みません。

複数の経路が共用する認証情報や接続先は設定に残します。アプリ全体に関わる導入や操作も同様です。経路ごとに選ぶ項目は、その値を使うノードが移設先の候補です。

たとえば翻訳サービスの認証キーは設定に残し、モデルは翻訳ノードで選ぶ案です。ページと節は Rust の名前で示します。

## 確認したことと残件

サイドバーから共通設定を開けます。検索結果の絞り込みと選んだ項目への移動は、既存の[設定画面](../../native/ui/src/settings_frame.rs)が受け持ちます。640×740の画面を使った模擬試験では共通設定を開いて日本語で検索し、下矢印と Enter で `transcription.engine` に移動しました。

初回設定カードからは音声認識のエンジンと、音声認識や翻訳のモデル取得先へ直接進めます。グラフで配置を変えた検索欄はノードの追加に使います。

> **訂正（2026年12月21日）**　`8b25025a7` のグラフの検索欄は既存のノードを探して詳細を開くためのものです。ノードの追加には別のダイアログを使います。下の表は当時の161件を対象としています。`240704988` の検索一覧には `resources.graph` が加わり、除外前の項目数は196件です。

今後は表示条件を変えながら全項目への移動を確かめます。移設先を確認したら、編集欄の移動と検索先の変更を一緒に行います。同じ値を編集できる場所は一つに保ちます。

## 項目一覧

| ID | 現在のページ | 現在の節 | 行き先案 | 理由 |
|---|---|---|---|---|
| `translation.model` | `Translation` | `TRANSLATION_LOCAL` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.downloads` | `Translation` | `TRANSLATION_LOCAL` | 設定 | アプリ共通の導入・起動・操作 |
| `translation.instructions` | `Translation` | `TRANSLATION` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.compute_device` | `Translation` | `TRANSLATION` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.compute_type` | `Translation` | `TRANSLATION` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.deepl_auth_key` | `Translation` | `TRANSLATION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.google_cloud_auth_key` | `Translation` | `TRANSLATION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.papago_client_id` | `Translation` | `TRANSLATION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.papago_auth_key` | `Translation` | `TRANSLATION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.plamo_auth_key` | `Translation` | `TRANSLATION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.select_plamo_model` | `Translation` | `TRANSLATION_API` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.gemini_auth_key` | `Translation` | `TRANSLATION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.select_gemini_model` | `Translation` | `TRANSLATION_API` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.openai_auth_key` | `Translation` | `TRANSLATION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.select_openai_model` | `Translation` | `TRANSLATION_API` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.groq_auth_key` | `Translation` | `TRANSLATION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.select_groq_model` | `Translation` | `TRANSLATION_API` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.openrouter_auth_key` | `Translation` | `TRANSLATION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.select_openrouter_model` | `Translation` | `TRANSLATION_API` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.lmstudio_url` | `Translation` | `TRANSLATION_SERVERS` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.lmstudio_connection` | `Translation` | `TRANSLATION_SERVERS` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.select_lmstudio_model` | `Translation` | `TRANSLATION_SERVERS` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.ollama_url` | `Translation` | `TRANSLATION_SERVERS` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.ollama_connection` | `Translation` | `TRANSLATION_SERVERS` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.select_ollama_model` | `Translation` | `TRANSLATION_SERVERS` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.openai_compatible_url` | `Translation` | `TRANSLATION_SERVERS` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.openai_compatible_auth_key` | `Translation` | `TRANSLATION_SERVERS` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `translation.select_openai_compatible_model` | `Translation` | `TRANSLATION_SERVERS` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `translation.temperature` | `Translation` | `TRANSLATION_LLM` | ノード詳細・翻訳 | 翻訳の機器・モデル・動作を個別に選ぶ |
| `voice_route.start_stop` | `Transcription` | `VOICE_ROUTE` | 設定 | アプリ共通の導入・起動・操作 |
| `voice_route.auto_mic_select` | `Transcription` | `VOICE_ROUTE` | 設定 | アプリ共通の導入・起動・操作 |
| `voice_route.microphone` | `Transcription` | `VOICE_ROUTE` | ノード詳細・入力・出力 | 入力・出力の機器・モデル・動作を個別に選ぶ |
| `voice_route.outputs` | `Transcription` | `VOICE_ROUTE` | ノード詳細・入力・出力 | 入力・出力の機器・モデル・動作を個別に選ぶ |
| `transcription.engine` | `Transcription` | `TRANSCRIPTION_ENGINE` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.server` | `Transcription` | `TRANSCRIPTION_LOCAL` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.mic_model` | `Transcription` | `TRANSCRIPTION_LOCAL` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.listening_model` | `Transcription` | `TRANSCRIPTION_LOCAL` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.downloads` | `Transcription` | `TRANSCRIPTION_LOCAL` | 設定 | アプリ共通の導入・起動・操作 |
| `transcription.groq_whisper_auth_key` | `Transcription` | `TRANSCRIPTION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `transcription.select_groq_whisper_model` | `Transcription` | `TRANSCRIPTION_API` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.openai_whisper_auth_key` | `Transcription` | `TRANSCRIPTION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `transcription.select_openai_whisper_model` | `Transcription` | `TRANSCRIPTION_API` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.deepgram_auth_key` | `Transcription` | `TRANSCRIPTION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `transcription.select_deepgram_model` | `Transcription` | `TRANSCRIPTION_API` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.custom_whisper_url` | `Transcription` | `TRANSCRIPTION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `transcription.custom_whisper_auth_key` | `Transcription` | `TRANSCRIPTION_API` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `transcription.select_custom_whisper_model` | `Transcription` | `TRANSCRIPTION_API` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.mic_avg_logprob` | `Transcription` | `TRANSCRIPTION_FILTER` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.mic_no_speech_prob` | `Transcription` | `TRANSCRIPTION_FILTER` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.speaker_avg_logprob` | `Transcription` | `TRANSCRIPTION_FILTER` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.speaker_no_speech_prob` | `Transcription` | `TRANSCRIPTION_FILTER` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.mic_confirm_before_send` | `Transcription` | `TRANSCRIPTION_MIC` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.mic_word_filter` | `Transcription` | `TRANSCRIPTION_MIC` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.mic_record_timeout` | `Transcription` | `TRANSCRIPTION_MIC` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.mic_phrase_timeout` | `Transcription` | `TRANSCRIPTION_MIC` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.mic_max_phrases` | `Transcription` | `TRANSCRIPTION_MIC` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.speaker_record_timeout` | `Transcription` | `TRANSCRIPTION_SPEAKER` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.speaker_phrase_timeout` | `Transcription` | `TRANSCRIPTION_SPEAKER` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `transcription.speaker_max_phrases` | `Transcription` | `TRANSCRIPTION_SPEAKER` | ノード詳細・音声認識 | 音声認識の機器・モデル・動作を個別に選ぶ |
| `vrchat.send_message_to_vrc` | `Vrchat` | `VRCHAT_CHATBOX` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vrchat.send_only_translated_messages` | `Vrchat` | `VRCHAT_CHATBOX` | ノード詳細・チャット送信 | 送信内容と通知の指定 |
| `vrchat.notification_vrc_sfx` | `Vrchat` | `VRCHAT_MORE` | ノード詳細・チャット送信 | 送信内容と通知の指定 |
| `vrchat.send_received_message_to_vrc` | `Vrchat` | `VRCHAT_MORE` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vrchat.vrc_mic_mute_sync` | `Vrchat` | `VRCHAT_MORE` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vrchat.vrchat_presence_check` | `Vrchat` | `VRCHAT_MORE` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vrchat.send_message_format` | `Vrchat` | `VRCHAT_FORMATS` | ノード詳細・チャット送信 | 送信内容と通知の指定 |
| `vrchat.received_message_format` | `Vrchat` | `VRCHAT_FORMATS` | ノード詳細・チャット送信 | 送信内容と通知の指定 |
| `vr.overlay_small_log` | `Vr` | `VR_CAPTIONS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.overlay_large_log` | `Vr` | `VR_CAPTIONS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.steamvr_auto_launch` | `Vr` | `VR_STEAMVR` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.overlay_vr_panel` | `Vr` | `VR_PANEL` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.reset_launcher` | `Vr` | `VR_PANEL` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.overlay_look` | `Vr` | `VR_LOOK` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.sample_text` | `Vr` | `VR_LOOK` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.desktop_overlay` | `Vr` | `VR_DESKTOP` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.desktop_overlay_position` | `Vr` | `VR_DESKTOP_LOOK` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.desktop_overlay_font_size` | `Vr` | `VR_DESKTOP_LOOK` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.desktop_overlay_display_duration` | `Vr` | `VR_DESKTOP_LOOK` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.desktop_overlay_opacity` | `Vr` | `VR_DESKTOP_LOOK` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.restore_default_settings` | `Vr` | `VR_LOOK` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.overlay_show_only_translated_messages` | `Vr` | `VR_COMMON` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.voice_typing_mode` | `Vr` | `VR_COMMON` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `vr.overlay_font_family` | `Vr` | `VR_FONT` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `voice_cable.guide` | `Tts` | `VIRTUAL_MIC` | 設定 | アプリ共通の導入・起動・操作 |
| `tts.mode` | `Tts` | `TTS_MAIN` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.target_slot` | `Tts` | `TTS_MAIN` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.output_device` | `Tts` | `TTS_MAIN` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.engine` | `Tts` | `TTS_ENGINE` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.multilingual_server` | `Tts` | `TTS_ENGINE` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.multilingual_voice` | `Tts` | `TTS_ENGINE` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.japanese_model` | `Tts` | `TTS_ENGINE` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.multilingual_model` | `Tts` | `TTS_ENGINE` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.start_at_launch` | `Tts` | `TTS_LOCAL` | 設定 | アプリ共通の導入・起動・操作 |
| `tts.downloads` | `Tts` | `TTS_LOCAL` | 設定 | アプリ共通の導入・起動・操作 |
| `tts.monitor` | `Tts` | `TTS_MONITOR` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.monitor_device` | `Tts` | `TTS_MONITOR` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.monitor_volume` | `Tts` | `TTS_MONITOR` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.mic_mode` | `Tts` | `TTS_MIC` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.direct_policy` | `Tts` | `TTS_MIC` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `tts.conversion` | `Tts` | `TTS_MIC` | ノード詳細・読み上げ | 読み上げの機器・モデル・動作を個別に選ぶ |
| `device.mic_host_device` | `Device` | `DEVICE_MIC` | ノード詳細・音声入出力 | 音声入出力の機器・モデル・動作を個別に選ぶ |
| `device.speaker_device` | `Device` | `DEVICE_SPEAKER` | ノード詳細・音声入出力 | 音声入出力の機器・モデル・動作を個別に選ぶ |
| `device.mic_sensitivity_mode` | `Device` | `DEVICE_MIC_SENSITIVITY` | ノード詳細・音声入出力 | 音声入出力の機器・モデル・動作を個別に選ぶ |
| `device.mic_check_volume` | `Device` | `DEVICE_MIC_SENSITIVITY` | ノード詳細・音声入出力 | 音声入出力の機器・モデル・動作を個別に選ぶ |
| `device.mic_threshold` | `Device` | `DEVICE_MIC_SENSITIVITY` | ノード詳細・音声入出力 | 音声入出力の機器・モデル・動作を個別に選ぶ |
| `device.speaker_sensitivity_mode` | `Device` | `DEVICE_SPEAKER_SENSITIVITY` | ノード詳細・音声入出力 | 音声入出力の機器・モデル・動作を個別に選ぶ |
| `device.speaker_check_volume` | `Device` | `DEVICE_SPEAKER_SENSITIVITY` | ノード詳細・音声入出力 | 音声入出力の機器・モデル・動作を個別に選ぶ |
| `device.speaker_threshold` | `Device` | `DEVICE_SPEAKER_SENSITIVITY` | ノード詳細・音声入出力 | 音声入出力の機器・モデル・動作を個別に選ぶ |
| `device.voice_route` | `Device` | `DEVICE_ROUTE` | 設定 | アプリ共通の導入・起動・操作 |
| `device.voice_mute` | `Device` | `DEVICE_ROUTE` | 設定 | アプリ共通の導入・起動・操作 |
| `rvc.rvc_runtime` | `Rvc` | `RVC` | ノード詳細・声質変換 | 声質変換の機器・モデル・動作を個別に選ぶ |
| `rvc.rvc_model` | `Rvc` | `RVC` | ノード詳細・声質変換 | 声質変換の機器・モデル・動作を個別に選ぶ |
| `rvc.rvc_index` | `Rvc` | `RVC` | ノード詳細・声質変換 | 声質変換の機器・モデル・動作を個別に選ぶ |
| `rvc.rvc_pitch` | `Rvc` | `RVC` | ノード詳細・声質変換 | 声質変換の機器・モデル・動作を個別に選ぶ |
| `rvc.rvc_index_rate` | `Rvc` | `RVC` | ノード詳細・声質変換 | 声質変換の機器・モデル・動作を個別に選ぶ |
| `rvc.source` | `Rvc` | `RVC` | ノード詳細・声質変換 | 声質変換の機器・モデル・動作を個別に選ぶ |
| `rvc.rvc_device` | `Rvc` | `RVC_WORKER` | ノード詳細・声質変換 | 声質変換の機器・モデル・動作を個別に選ぶ |
| `rvc.rvc_threads` | `Rvc` | `RVC_WORKER` | ノード詳細・声質変換 | 声質変換の機器・モデル・動作を個別に選ぶ |
| `rvc.rvc_highpass` | `Rvc` | `RVC_WORKER` | ノード詳細・声質変換 | 声質変換の機器・モデル・動作を個別に選ぶ |
| `advanced.auto_export_message_logs` | `AdvancedSettings` | `ADVANCED_LOGS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.message_logs_destination` | `AdvancedSettings` | `ADVANCED_LOGS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `usage_data.send` | `AdvancedSettings` | `TELEMETRY` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.open_config_filepath` | `AdvancedSettings` | `ADVANCED_CONFIG_FILE` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.gpu_check` | `AdvancedSettings` | `ADVANCED_GPU_CHECK` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.osc_ip_address` | `AdvancedSettings` | `ADVANCED_OSC` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.osc_port` | `AdvancedSettings` | `ADVANCED_OSC` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.osc_query` | `AdvancedSettings` | `ADVANCED_OSC` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.enable_websocket` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.websocket_host` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.websocket_port` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.websocket_tls_cert_file` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `advanced.websocket_tls_key_file` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `advanced.websocket_url` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `advanced.websocket_token` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `advanced.websocket_speaker_names` | `AdvancedSettings` | `ADVANCED_WEBSOCKET` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.enable_obs_browser_source` | `AdvancedSettings` | `ADVANCED_OBS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.obs_browser_source_url` | `AdvancedSettings` | `ADVANCED_OBS` | 設定 | 複数の経路で共用する認証情報と接続先 |
| `advanced.obs_browser_source_port` | `AdvancedSettings` | `ADVANCED_OBS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.obs_browser_source_max_messages` | `AdvancedSettings` | `ADVANCED_OBS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.obs_browser_source_display_duration` | `AdvancedSettings` | `ADVANCED_OBS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.obs_browser_source_fadeout_duration` | `AdvancedSettings` | `ADVANCED_OBS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.obs_browser_source_font_size` | `AdvancedSettings` | `ADVANCED_OBS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.obs_browser_source_font_color` | `AdvancedSettings` | `ADVANCED_OBS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.obs_browser_source_font_outline_thickness` | `AdvancedSettings` | `ADVANCED_OBS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.obs_browser_source_font_outline_color` | `AdvancedSettings` | `ADVANCED_OBS` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.rvc_block_ms` | `AdvancedSettings` | `ADVANCED_RVC` | ノード詳細・声質変換 | 変換時の処理単位 |
| `advanced.safe_mode` | `AdvancedSettings` | `ADVANCED_SAFE_MODE` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `advanced.resource_budget_deduction` | `AdvancedSettings` | `ADVANCED_SAFE_MODE` | 設定 | アプリ共通の連携先・送信許可・表示・資源管理 |
| `models.catalog` | `AdvancedSettings` | `MODEL_DOWNLOADS` | 設定 | アプリ共通の導入・起動・操作 |
| `models.user_models` | `AdvancedSettings` | `USER_MODELS` | 設定 | アプリ共通の導入・起動・操作 |
| `runtimes.catalog` | `AdvancedSettings` | `RUNTIME_SETUP` | 設定 | アプリ共通の導入・起動・操作 |
| `ocr.status` | `Ocr` | `OCR_STATUS` | ノード詳細・チャット読み取り | チャット読み取りの機器・モデル・動作を個別に選ぶ |
| `ocr.source_language` | `Ocr` | `OCR_STATUS` | ノード詳細・チャット読み取り | チャット読み取りの機器・モデル・動作を個別に選ぶ |
| `ocr.models` | `Ocr` | `OCR_MODELS` | ノード詳細・チャット読み取り | チャット読み取りの機器・モデル・動作を個別に選ぶ |
| `ocr.detector` | `Ocr` | `OCR_DETECTION` | ノード詳細・チャット読み取り | チャット読み取りの機器・モデル・動作を個別に選ぶ |
| `ocr.region` | `Ocr` | `OCR_DETECTION` | ノード詳細・チャット読み取り | チャット読み取りの機器・モデル・動作を個別に選ぶ |
| `ocr.chatbox_filter` | `Ocr` | `OCR_DETECTION` | ノード詳細・チャット読み取り | チャット読み取りの機器・モデル・動作を個別に選ぶ |
| `ocr.window_title` | `Ocr` | `OCR_CAPTURE` | ノード詳細・チャット読み取り | チャット読み取りの機器・モデル・動作を個別に選ぶ |
| `ocr.poll_interval_ms` | `Ocr` | `OCR_PERFORMANCE` | ノード詳細・チャット読み取り | チャット読み取りの機器・モデル・動作を個別に選ぶ |
| `ocr.min_confidence` | `Ocr` | `OCR_PERFORMANCE` | ノード詳細・チャット読み取り | チャット読み取りの機器・モデル・動作を個別に選ぶ |
| `ocr.bubble_min_text_length` | `Ocr` | `OCR_PERFORMANCE` | ノード詳細・チャット読み取り | チャット読み取りの機器・モデル・動作を個別に選ぶ |
