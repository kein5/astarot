//! Offscreen CPUI tests for [`BundledAsrProposal`]: all 5 states (Ask, Switching, Failed,
//! Switched, KeptExternal), English and Japanese copy, keyboard-only operation (Tab / Space /
//! Escape), narrow width layout without overflow or button overlap, and reproducible PNG capture
//! using the packaged `NotoSansJP[wght].ttf`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use astarot_i18n::keys::main_page;
use astarot_i18n::keys::model_downloads::bundled_asr_proposal as text;
use astarot_i18n::tr;
use astarot_ui::bundled_asr_proposal::{BundledAsrProposal, Outcome, Phase};
use astarot_ui::settings_frame::PageId;
use cpui::accesskit::{Node, NodeId, Role};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::{FontConfig, FontStrategy, SegalTheme};

struct Host {
    proposal: BundledAsrProposal,
    theme: SegalTheme,
    offer_open_page: bool,
    opened_transcription: usize,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        ui.column().fill().bg(theme.palette.canvas).p(theme.spacing.medium).gap(theme.spacing.small).children(|ui| {
            self.proposal.show_outcome(ui, &theme);
        });
        if self.offer_open_page {
            let mut open = || {
                self.opened_transcription += 1;
            };
            self.proposal.show(ui, &theme, None, None, Some(&mut open));
        } else {
            self.proposal.show(ui, &theme, None, None, None);
        }
    }
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: Host,
    width: f32,
    start: Instant,
    ms: u64,
}

impl Stage {
    fn new(width: f32, height: f32, phase: Option<Phase>, outcome: Option<Outcome>, offer_open_page: bool) -> Self {
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut proposal = BundledAsrProposal::default();
        proposal.set_ready_for_test(true);
        proposal.set_state_for_test(phase, outcome);
        let app = Host { proposal, theme, offer_open_page, opened_transcription: 0 };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::new(width, height, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, width, start: Instant::now(), ms: 0 };
        stage.frames(4);
        stage
    }

    fn with_packaged_font(width: f32, height: f32, phase: Option<Phase>, outcome: Option<Outcome>, offer_open_page: bool) -> Self {
        let font = repo_root().join("fonts").join("NotoSansJP[wght].ttf");
        assert!(font.is_file(), "packaged font missing: {}", font.display());
        let font_config = FontConfig::default().with_strategy(FontStrategy::FontFile { path: font, fallback_os: false });
        let font_set = font_config.to_cpui_font_set();
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut proposal = BundledAsrProposal::default();
        proposal.set_ready_for_test(true);
        proposal.set_state_for_test(phase, outcome);
        let app = Host { proposal, theme, offer_open_page, opened_transcription: 0 };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::with_fonts(width, height, 1.0, &font_set).expect("offscreen");
        let mut stage = Self { ctx, target, app, width, start: Instant::now(), ms: 0 };
        stage.frames(4);
        stage
    }

    fn frame(&mut self) {
        self.ms += 16;
        self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
        let _ = self.ctx.frame(&mut self.target, &mut self.app);
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame();
        }
    }

    fn press_key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frames(3);
    }

    fn nodes(&self) -> Vec<(NodeId, Node)> {
        self.ctx.accessibility().nodes
    }

    fn texts(&self) -> Vec<String> {
        self.nodes()
            .into_iter()
            .flat_map(|(_, node)| {
                [node.label().map(str::to_owned), node.value().map(str::to_owned)]
                    .into_iter()
                    .flatten()
            })
            .collect()
    }

    fn buttons(&self) -> Vec<(String, Rect, bool)> {
        self.nodes()
            .into_iter()
            .filter(|(_, node)| node.role() == Role::Button)
            .map(|(_, node)| {
                let b = node.bounds().unwrap_or_default();
                let rect = Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32);
                (node.label().unwrap_or_default().to_owned(), rect, node.is_disabled())
            })
            .collect()
    }

    fn focused_label(&self) -> Option<String> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        tree.nodes.into_iter().find(|(id, _)| *id == focus).and_then(|(_, n)| n.label().map(str::to_owned))
    }

    fn assert_buttons_fit_and_do_not_overlap(&self, label: &str) {
        let buttons = self.buttons();
        for (name, rect, _) in &buttons {
            assert!(
                rect.x >= -1.0 && rect.x + rect.w <= self.width + 1.0 && rect.w > 0.0 && rect.h > 0.0,
                "{label}: button '{name}' out of viewport width {} (rect={rect:?})",
                self.width
            );
        }
        for i in 0..buttons.len() {
            for j in (i + 1)..buttons.len() {
                let (a_name, a, _) = &buttons[i];
                let (b_name, b, _) = &buttons[j];
                let overlap_x = a.x < b.x + b.w - 0.5 && b.x < a.x + a.w - 0.5;
                let overlap_y = a.y < b.y + b.h - 0.5 && b.y < a.y + a.h - 0.5;
                assert!(
                    !(overlap_x && overlap_y),
                    "{label}: buttons '{a_name}' ({a:?}) and '{b_name}' ({b:?}) overlap"
                );
            }
        }
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn png(width: u32, height: u32, pixels: &[u32]) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    let mut raw = Vec::with_capacity((width * height * 3 + height) as usize);
    for row in pixels.chunks(width as usize) {
        raw.push(0);
        for pixel in row {
            raw.extend([(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8]);
        }
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    let mut data = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    while let Some(block) = blocks.next() {
        data.push(u8::from(blocks.peek().is_none()));
        data.extend((block.len() as u16).to_le_bytes());
        data.extend((!(block.len() as u16)).to_le_bytes());
        data.extend(block);
    }
    data.extend(((b << 16) | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &data);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn all_five_states_render_cleanly_in_both_languages_and_narrow_width() {
    for lang in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(lang);
        let open_page_label = tr!(main_page::feature_settings::OPEN_PAGE, page = PageId::Transcription.label().to_string()).to_string();
        let detail = astarot_i18n::keys::realtime_toggle::REALTIME_SETTINGS_INVALID.to_string();

        for width in [720.0_f32, 360.0_f32] {
            // 1. Ask (external server currently selected)
            let ask = Stage::new(width, 520.0, Some(Phase::Ask), None, true);
            let texts = ask.texts();
            assert!(texts.iter().any(|t| t == &text::TITLE.to_string()), "{lang}@{width}: {texts:?}");
            for key in [text::EXTERNAL_SOURCE, text::INTERNAL_SOURCE, text::MIC_INPUT, text::LISTENING_INPUT, text::STOP_THESE] {
                assert!(texts.contains(&key.to_string()), "{lang}@{width}: {texts:?}");
            }
            assert!(texts.iter().any(|t| t == &text::NOTE.to_string()), "{lang}@{width}: {texts:?}");
            assert!(texts.iter().any(|t| t == &text::ACCEPT.to_string()), "{lang}@{width}: {texts:?}");
            assert!(texts.iter().any(|t| t == &text::DECLINE.to_string()), "{lang}@{width}: {texts:?}");
            ask.assert_buttons_fit_and_do_not_overlap(&format!("ask-{lang}-{width}"));

            // 2. Switching (waiting — both buttons disabled to prevent double-submit, label unchanged for zero layout shift)
            let switching = Stage::new(width, 520.0, Some(Phase::Switching), None, true);
            let texts = switching.texts();
            assert!(texts.iter().any(|t| t == &text::SWITCHING.to_string()), "{lang}@{width}: {texts:?}");
            let btns = switching.buttons();
            assert!(btns.iter().any(|(name, _, disabled)| name == &text::ACCEPT.to_string() && *disabled));
            assert!(btns.iter().any(|(name, _, disabled)| name == &text::DECLINE.to_string() && *disabled));
            switching.assert_buttons_fit_and_do_not_overlap(&format!("switching-{lang}-{width}"));

            // 3. Failed (model applied, server switch failed — offers retry, keep external, and Settings link)
            let failed = Stage::new(width, 520.0, Some(Phase::Failed { message: detail.clone() }), None, true);
            let texts = failed.texts();
            assert!(texts.iter().any(|t| t == &text::FAILED.to_string()), "{lang}@{width}: {texts:?}");
            assert!(texts.iter().any(|t| t == &detail), "{lang}@{width}: {texts:?}");
            assert!(texts.iter().any(|t| t == &text::RETRY.to_string()), "{lang}@{width}: {texts:?}");
            assert!(texts.iter().any(|t| t == &open_page_label), "{lang}@{width}: {texts:?}");
            assert!(texts.iter().any(|t| t == &text::DECLINE.to_string()), "{lang}@{width}: {texts:?}");
            failed.assert_buttons_fit_and_do_not_overlap(&format!("failed-{lang}-{width}"));

            // 4. Switched (success inline readout, dialog closed)
            let switched = Stage::new(width, 520.0, None, Some(Outcome::Switched), true);
            let texts = switched.texts();
            assert!(texts.iter().any(|t| t == &text::SWITCHED.to_string()), "{lang}@{width}: {texts:?}");
            assert!(!texts.iter().any(|t| t == &text::TITLE.to_string()), "{lang}@{width}: dialog must stay closed");

            // 5. KeptExternal (declined inline readout, dialog closed)
            let kept = Stage::new(width, 520.0, None, Some(Outcome::KeptExternal), true);
            let texts = kept.texts();
            assert!(texts.iter().any(|t| t == &text::KEPT_EXTERNAL.to_string()), "{lang}@{width}: {texts:?}");
            assert!(!texts.iter().any(|t| t == &text::TITLE.to_string()), "{lang}@{width}: dialog must stay closed");
        }
    }
}

#[test]
fn keyboard_only_tab_escape_and_decline_work_in_both_languages() {
    for lang in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(lang);
        let open_page_label = tr!(main_page::feature_settings::OPEN_PAGE, page = PageId::Transcription.label().to_string()).to_string();

        // Escape dismisses safely and records KeptExternal.
        let mut stage = Stage::new(640.0, 480.0, Some(Phase::Ask), None, false);
        assert_eq!(stage.focused_label().as_deref(), Some(text::DECLINE.to_string().as_str()));
        stage.press_key(Key::Escape);
        assert_eq!(stage.app.proposal.phase(), None);
        assert_eq!(stage.app.proposal.outcome(), Some(Outcome::KeptExternal));

        // Space on focused Decline button dismisses safely.
        let mut stage = Stage::new(640.0, 480.0, Some(Phase::Ask), None, false);
        assert_eq!(stage.focused_label().as_deref(), Some(text::DECLINE.to_string().as_str()));
        stage.press_key(Key::Space);
        assert_eq!(stage.app.proposal.phase(), None);
        assert_eq!(stage.app.proposal.outcome(), Some(Outcome::KeptExternal));

        // Tab in Ask moves from Decline to enabled Accept button.
        let mut stage = Stage::new(640.0, 480.0, Some(Phase::Ask), None, false);
        assert_eq!(stage.focused_label().as_deref(), Some(text::DECLINE.to_string().as_str()));
        stage.press_key(Key::Tab);
        assert_eq!(stage.focused_label().as_deref(), Some(text::ACCEPT.to_string().as_str()));

        // In Failed state with Settings link (ready -> initial focus on Retry),
        // Tab reaches Open Settings button and Space activates it.
        let detail = astarot_i18n::keys::realtime_toggle::REALTIME_SETTINGS_INVALID.to_string();
        let mut stage = Stage::new(640.0, 480.0, Some(Phase::Failed { message: detail }), None, true);
        assert_eq!(stage.focused_label().as_deref(), Some(text::RETRY.to_string().as_str()));
        let mut reached = false;
        for _ in 0..5 {
            stage.press_key(Key::Tab);
            if stage.focused_label().as_deref() == Some(open_page_label.as_str()) {
                reached = true;
                break;
            }
        }
        assert!(reached, "{lang}: Tab never reached '{open_page_label}'");
        stage.press_key(Key::Space);
        assert_eq!(stage.app.opened_transcription, 1);
        assert_eq!(stage.app.proposal.phase(), None);
        assert_eq!(stage.app.proposal.outcome(), Some(Outcome::KeptExternal));
    }
}

/// Regression test: on Advanced settings, `ModelDownloads` and `UserModels` both call
/// `BundledAsrProposal::show` every frame inside the same CPUI root. With distinct per-owner
/// dialog keys, an idle sibling (`phase == None`) must never close the active owner's dialog.
#[test]
fn sibling_proposal_owners_in_same_window_do_not_close_each_other() {
    use astarot_ui::bundled_asr_proposal::{DOWNLOADS_DIALOG_KEY, USER_MODELS_DIALOG_KEY};

    struct SiblingHost {
        theme: SegalTheme,
        downloads: BundledAsrProposal,
        user_models: BundledAsrProposal,
    }

    impl App for SiblingHost {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let theme = self.theme;
            self.downloads.show(ui, &theme, None, None, None);
            self.user_models.show(ui, &theme, None, None, None);
        }
    }

    let _language = astarot_i18n::testing::use_language("en");
    let font_set = FontConfig::default().to_cpui_font_set();
    let theme = SegalTheme::lilac().with_reduced_motion(true);

    // Direction 1: downloads opens proposal, user_models is idle on the same frame.
    {
        let mut downloads = BundledAsrProposal::with_key(DOWNLOADS_DIALOG_KEY);
        downloads.set_ready_for_test(true);
        downloads.propose();
        let mut user_models = BundledAsrProposal::with_key(USER_MODELS_DIALOG_KEY);
        user_models.set_ready_for_test(true);

        let mut app = SiblingHost { theme, downloads, user_models };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::with_fonts(720.0, 480.0, 1.0, &font_set).expect("offscreen");
        for _ in 0..5 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert_eq!(app.downloads.phase(), Some(&Phase::Ask), "idle user_models must not close downloads' proposal");
        assert_eq!(app.downloads.outcome(), None);
        assert_eq!(app.user_models.phase(), None);
        assert_eq!(app.user_models.outcome(), None);
        let texts: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .collect();
        assert!(texts.iter().any(|t| t == &text::ACCEPT.to_string()), "Accept button missing: {texts:?}");
        assert!(texts.iter().any(|t| t == &text::DECLINE.to_string()), "Decline button missing: {texts:?}");
    }

    // Direction 2: user_models opens proposal, downloads is idle on the same frame.
    {
        let mut downloads = BundledAsrProposal::with_key(DOWNLOADS_DIALOG_KEY);
        downloads.set_ready_for_test(true);
        let mut user_models = BundledAsrProposal::with_key(USER_MODELS_DIALOG_KEY);
        user_models.set_ready_for_test(true);
        user_models.propose();

        let mut app = SiblingHost { theme, downloads, user_models };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::with_fonts(720.0, 480.0, 1.0, &font_set).expect("offscreen");
        for _ in 0..5 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert_eq!(app.user_models.phase(), Some(&Phase::Ask), "idle downloads must not close user_models' proposal");
        assert_eq!(app.user_models.outcome(), None);
        assert_eq!(app.downloads.phase(), None);
        assert_eq!(app.downloads.outcome(), None);
    }
}

#[test]
#[ignore = "requires ASTAROT_PROPOSAL_SHOTS_DIR"]
fn proposal_five_states_are_drawn_for_visual_review() {
    let dir = PathBuf::from(std::env::var("ASTAROT_PROPOSAL_SHOTS_DIR").expect("set ASTAROT_PROPOSAL_SHOTS_DIR"));
    std::fs::create_dir_all(&dir).expect("create screenshots dir");

    for (lang, width, tag) in [("ja", 720.0_f32, "ja-desktop"), ("ja", 360.0_f32, "ja-narrow"), ("en", 720.0_f32, "en-desktop")] {
        let _language = astarot_i18n::testing::use_language(lang);
        let detail = astarot_i18n::keys::realtime_toggle::REALTIME_SETTINGS_INVALID.to_string();
        let cases: [(&str, Option<Phase>, Option<Outcome>); 5] = [
            ("1-ask", Some(Phase::Ask), None),
            ("2-switching", Some(Phase::Switching), None),
            ("3-failed", Some(Phase::Failed { message: detail }), None),
            ("4-switched", None, Some(Outcome::Switched)),
            ("5-kept-external", None, Some(Outcome::KeptExternal)),
        ];
        for (state, phase, outcome) in cases {
            let stage = Stage::with_packaged_font(width, 480.0, phase, outcome, true);
            let pic = stage.target.snapshot();
            let path = dir.join(format!("{tag}-{state}.png"));
            std::fs::write(&path, png(pic.width, pic.height, &pic.pixels)).expect("write png");
            println!("wrote {}", path.display());
        }
    }
}
