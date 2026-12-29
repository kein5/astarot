//! Proxy settings use the listening transcript and the existing speech route.
//! A notice receipt survives visits. A review and its answers never do.
use super::*;
use astarot_core::protocol::input::{
    ProxyOptionsChange, TalkAiProxyBackendInput, TalkAiProxyNoticeAckInput,
};
use crate::core_link::talk_ai::Consent;
use crate::experimental_page::AvatarParameters;
use crate::model_downloads::ModelDownloads;
use crate::setting_rows::{SliderRow, Sliders, land, slider_row};
use segal_cpui::{SwitchOptions, scaled_switch, setting_toggle_row};
use std::time::{Duration, Instant};
use text::proxy::{self as p, consent};

pub(super) const NAMES: &str = rows::PROXY_NAMES;
pub(super) const NOTE: &str = rows::PROXY_INSTRUCTIONS;
pub(super) const MODEL: &str = rows::PROXY_MODEL;
pub(super) const URL: &str = rows::PROXY_LOCAL_URL;
const BACKEND: &str = rows::PROXY_BACKEND;
const OPTIONS: &str = "talk_ai_proxy_options";
const ACK: &str = "talk_ai_proxy_notice_ack";
const INTERVAL: Duration = Duration::from_secs(2);

pub(super) fn names(value: &str) -> Vec<&str> {
    value.split([',', '、', '，']).map(str::trim).filter(|name| !name.is_empty()).collect()
}

#[derive(Default)]
pub(super) struct Proxy {
    slot: RequestSlot,
    next: Option<Instant>,
    ready: Option<Readiness>,
    error: Option<String>,
    models: ModelDownloads,
    sliders: Sliders,
    pub(super) review: Option<Confirmation>,
}

#[derive(serde::Deserialize, PartialEq, Clone)]
struct Readiness {
    backend: String,
    destination: String,
    missing: Vec<String>,
    notice_version: i64,
    notice_acknowledged: bool,
}

#[derive(PartialEq)]
struct Details {
    ready: Readiness,
    names: Vec<String>,
    note: String,
    model: String,
    options: Value,
    avatar: Option<String>,
    epoch: u64,
}

pub(super) struct Confirmation {
    details: Details,
    checks: [bool; 3],
    mic: bool,
}

impl Confirmation {
    fn new(details: Details) -> Self {
        Self { details, checks: [false; 3], mic: false }
    }

    fn receipt(&self) -> Option<i64> {
        let r = &self.details.ready;
        (!r.notice_acknowledged && self.checks.iter().all(|v| *v)).then_some(r.notice_version)
    }

    fn consent(&self) -> Option<Consent<'_>> {
        let r = &self.details.ready;
        (r.notice_acknowledged && self.mic).then_some(Consent::Proxy {
            backend: &r.backend,
            destination: &r.destination,
            virtual_mic_ack: self.mic,
        })
    }
}

impl Proxy {
    fn reviewing(&mut self, details: &Details) -> bool {
        if self.review.as_ref().is_some_and(|r| &r.details != details) {
            self.review = None;
        }
        self.review.is_some()
    }

    fn poll(&mut self, ui: &mut Ui<'_>, link: &CoreLink, now: Instant) {
        if let Some(reply) = self.slot.poll(link) {
            self.error = reply.outcome.as_ref().err().map(|e| refusal_words(e, &reply.endpoint));
            self.ready = reply.outcome.ok().and_then(|v| serde_json::from_value(v).ok());
            if self.ready.is_none() && self.error.is_none() {
                self.error = Some(text::errors::TALK_REQUEST_FAILED.to_string());
            }
        }
        if !self.slot.is_pending() && self.next.is_none_or(|next| now >= next) {
            self.slot.send_command(link, CoreCommand::GetTalkAiProxyReadiness);
            self.next = Some(now + INTERVAL);
        }
        ui.request_repaint_after(self.next.unwrap_or(now).saturating_duration_since(now).max(Duration::from_millis(50)));
    }

    pub(super) fn invalidate(&mut self) {
        self.slot.cancel();
        self.next = None;
        self.ready = None;
        self.review = None;
        self.error = None;
    }
}

fn missing(code: &str) -> String {
    Key::find(&format!("talk_ai.proxy.missing.{code}"))
        .or_else(|| Key::find(&format!("talk_ai.errors.{code}")))
        .filter(|k| k.variables().is_empty())
        .map_or_else(|| tr!(text::errors::OTHER, code = code).to_string(), |k| k.to_string())
}

pub(super) fn status(ui: &mut Ui<'_>, theme: &SegalTheme, view: &crate::core_link::talk_ai::Snapshot) {
    if !locked(view.phase) {
        if let Some(code) = &view.error {
            let tone = if code == "talk_proxy_unattended" { ReadoutTone::Info } else { ReadoutTone::Failed };
            segal_cpui::view!(ui, theme, {
                <status_readout tone={tone} message={&missing(code)} />
            });
        }
        return;
    }
    let label = match view.proxy_state.as_deref() {
        _ if view.phase == Phase::Stopping => text::band::ENDING,
        Some("listening") => p::state::LISTENING,
        Some("thinking") => p::state::THINKING,
        Some("answering") => p::state::ANSWERING,
        Some("yielded") => p::state::YIELDED,
        Some("muted") => p::state::MUTED,
        Some("rate_limited") => p::state::RATE_LIMITED,
        _ => p::state::CONNECTING,
    };
    segal_cpui::view!(ui, theme, {
        <status_readout tone={ReadoutTone::Info} message={&label.to_string()} />
    });
}

pub(super) fn button(ui: &mut Ui<'_>, page: &mut PageUi<'_>, label: Key, disabled: bool) -> bool {
    let response = ui.button(label.to_string()).disabled(disabled).response();
    if !disabled {
        page.tab_stop(&response);
    }
    !disabled && response.clicked()
}

impl TalkAiPage {
    pub(super) fn proxy_settings(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: &CoreLink,
    ) -> Option<PageId> {
        let mut changed = false;
        for id in [NAMES, NOTE, MODEL, URL, BACKEND, OPTIONS, ACK] {
            if self.writes.take_ended(id) {
                changed = true;
                if matches!(id, NAMES | NOTE | MODEL | URL) && self.writes.refusal(id).is_none() {
                    self.fields.sent(id);
                }
            }
        }
        if changed {
            self.proxy.invalidate();
        }
        let now = Instant::now();
        segal_cpui::view!(ui, theme, {
            <status_readout tone={ReadoutTone::Info} message={&p::LEAD.to_string()} />
        });
        let backend = config.read(keys::TALK_AI_PROXY_BACKEND);
        let local = backend == "local";
        let model = config.read(keys::TALK_AI_PROXY_MODEL);
        let url = config.read(keys::TALK_AI_PROXY_LOCAL_URL);
        let names = config.read(keys::TALK_AI_PROXY_NAMES);
        let note = config.read(keys::TALK_AI_PROXY_INSTRUCTIONS);
        self.field(ui, theme, page, Some(link), NAMES, p::names::LABEL, p::names::DESC, &names.join(", "), Some(placeholder_text::PROXY_NAMES.to_string()));
        self.field(ui, theme, page, Some(link), NOTE, p::instructions::LABEL, p::instructions::DESC, &note, Some(placeholder_text::PROXY_NOTE.to_string()));
        let services =
            [("openai".to_owned(), p::backend::OPENAI.to_string()), ("local".to_owned(), p::backend::LOCAL.to_string())];
        if let Some(next) = choice_row(
            ui,
            theme,
            page,
            ChoiceRow {
                blocked: None,
                id: BACKEND,
                label: p::backend::LABEL,
                description: Some(p::backend::DESC),
                value: &backend,
                options: &services,
                disabled: self.writes.is_pending(BACKEND),
                refusal: self.writes.refusal(BACKEND),
            },
        ) {
            self.writes.send_command(
                link,
                BACKEND,
                CoreCommand::SetTalkAiProxyBackend(Option::<TalkAiProxyBackendInput>::from_request(&json!(next))),
            );
        }
        if local {
            self.field(ui, theme, page, Some(link), URL, p::local_url::LABEL, p::local_url::DESC, &url, Some(example_placeholder("http://127.0.0.1:11434/v1")));
        } else {
            self.fields.forget(URL);
        }
        // The sample is a model of the service chosen above: a local name under the cloud
        // service, or the other way round, would send the user to a model that is not there.
        let model_sample = if local { placeholder_text::PROXY_MODEL_LOCAL } else { placeholder_text::PROXY_MODEL_CLOUD };
        self.field(ui, theme, page, Some(link), MODEL, p::model::LABEL, p::model::DESC, &model, Some(model_sample.to_string()));
        let options = config.read_json(keys::TALK_AI_PROXY_OPTIONS);
        self.proxy_options(ui, theme, page, link, &options);

        let mut open = None;
        if config.read_json(keys::REALTIME_ASR_SETTINGS)["server"] == "bundled" {
            if let Some(wait) = self.proxy.models.poll(link, now) {
                ui.request_repaint_after(wait);
            }
            let speech = config.read_json(keys::SPEECH_SERVER_SETTINGS);
            if let Some(words) = recommendation(&self.proxy.models, &speech["profiles"]["asr"], astarot_i18n::language()) {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Info} message={&words} />
                });
            }
        }
        if button(ui, page, labels::PROXY_LISTENING, false) {
            open = Some(PageId::Transcription);
        }
        if button(ui, page, labels::PROXY_SPEECH, false) {
            open = Some(PageId::Tts);
        }

        if self.writes.has_pending() {
            self.proxy.invalidate();
            ui.request_repaint();
            return open;
        }
        self.proxy.poll(ui, link, now);
        if let Some(error) = &self.proxy.error {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Failed} message={error} />
            });
        }
        if let Some(error) = self.writes.refusal(ACK) {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Failed} message={error} />
            });
        }
        let Some(ready) = self.proxy.ready.as_ref() else {
            self.proxy.review = None;
            if self.proxy.error.is_none() {
                segal_cpui::loading_readout(ui, theme, &labels::PROXY_CHECKING.to_string(), 0);
            }
            return open;
        };
        if !ready.missing.is_empty() {
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{p::NEEDS.to_string()}</text>
            });
            for code in &ready.missing {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Warning} message={&missing(code)} />
                });
                if code == "talk_proxy_feedback" && button(ui, page, labels::PROXY_DEVICE, false) {
                    open = Some(PageId::Device);
                }
            }
        }
        let blocked = self.review.is_some()
            || open.is_some()
            || !ready.missing.is_empty()
            || ready.backend != backend
            || ready.destination.trim().is_empty()
            || (local && ready.destination != url)
            || ready.notice_version <= 0
            || names.is_empty()
            || model.is_empty()
            || [NAMES, NOTE, MODEL, URL, BACKEND, OPTIONS].iter().any(|id| {
                (*id != URL || local)
                    && (self.fields.is_changed(id) || self.fields.problem(id).is_some() || self.writes.refusal(id).is_some())
            });
        let avatar = AvatarParameters::of(&config.read_json(keys::AVATAR_PARAMETERS));
        let avatar = (config.read_json(keys::EXPERIMENTAL_FEATURES)["avatar_parameters"] == true
            && avatar.proxy
            && !avatar.name("proxy").is_empty())
        .then(|| avatar.name("proxy").to_owned());
        let details =
            Details { ready: ready.clone(), names, note, model, options, avatar, epoch: link.backend().core().delivery_epoch() };
        if blocked || !self.proxy.reviewing(&details) {
            self.proxy.review = button(ui, page, p::START, blocked).then(|| Confirmation::new(details));
        } else {
            self.proxy_review(ui, theme, page, link);
        }
        open
    }

    fn proxy_options(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: &CoreLink, options: &Value) {
        for (row_id, key, label, desc, min, max) in [
            (rows::PROXY_RESUME_SECONDS, "resume_seconds", p::resume_seconds::LABEL, p::resume_seconds::DESC, 5, 300),
            (rows::PROXY_PER_MINUTE, "per_minute", p::per_minute::LABEL, p::per_minute::DESC, 1, 20),
            (rows::PROXY_PER_TEN_MINUTES, "per_ten_minutes", p::per_ten_minutes::LABEL, p::per_ten_minutes::DESC, 1, 100),
            (rows::PROXY_AUTO_STOP_MINUTES, "auto_stop_minutes", p::auto_stop::LABEL, p::auto_stop::DESC, 0, 480),
        ] {
            let said = |value: i64| match key {
                "resume_seconds" => tr!(p::resume_seconds::VALUE, seconds = value).to_string(),
                "auto_stop_minutes" if value == 0 => p::auto_stop::OFF.to_string(),
                "auto_stop_minutes" => tr!(p::auto_stop::VALUE, minutes = value).to_string(),
                _ => tr!(p::COUNT_VALUE, count = value).to_string(),
            };
            if let Some(value) = slider_row(
                ui,
                theme,
                page,
                &mut self.proxy.sliders,
                SliderRow {
                    blocked: None,
                    id: row_id,
                    label,
                    description: Some(desc),
                    value: options[key].as_i64().unwrap_or(min),
                    min,
                    max,
                    step: 1,
                    said: &said,
                    disabled: self.writes.is_pending(OPTIONS),
                    refusal: None,
                },
            ) {
                self.writes.send_command(
                    link,
                    OPTIONS,
                    CoreCommand::SetTalkAiProxyOptions(Option::<ProxyOptionsChange>::from_request(&json!({(key):value}))),
                );
            }
        }
        for (row_id, key, label, desc) in [
            (rows::PROXY_QUIET_GREETING, "quiet_greeting", p::quiet_greeting::LABEL, p::quiet_greeting::DESC),
            (rows::PROXY_CHATBOX, "chatbox", p::chatbox::LABEL, p::chatbox::DESC),
        ] {
            let label = label.to_string();
            let desc = desc.to_string();
            let mut on = options[key] == true;
            let disabled = self.writes.is_pending(OPTIONS);
            let mut switch_resp = None;
            let interaction = page.row(ui, row_id, 0.0, |ui, page| {
                setting_toggle_row(ui, theme, &label, Some(&desc), |ui| {
                    let response = scaled_switch(
                        ui,
                        theme,
                        &mut on,
                        "",
                        SwitchOptions { disabled, name: Some(&label), description: Some(&desc), at_row_end: true, ..Default::default() },
                    );
                    land(ui, page, row_id, &response, disabled);
                    let focused = response.focused();
                    switch_resp = Some(response);
                    focused
                })
            });
            if let Some(switch) = switch_resp.as_ref()
                && interaction.apply_to_switch(ui, switch, &mut on, disabled)
            {
                self.writes.send_command(
                    link,
                    OPTIONS,
                    CoreCommand::SetTalkAiProxyOptions(Option::<ProxyOptionsChange>::from_request(&json!({(key):on}))),
                );
            }
        }
        said_under(ui, theme, None, self.writes.refusal(OPTIONS));
    }

    fn proxy_review(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: &CoreLink) {
        let Some(review) = self.proxy.review.as_mut() else { return };
        let d = &review.details;
        let cloud = d.ready.backend == "openai";
        let name = if cloud { p::backend::OPENAI } else { p::backend::LOCAL };
        segal_cpui::view!(ui, theme, {
            <text class="w-full">{consent::TITLE.to_string()}</text>
            <text class="w-full">{tr!(consent::WHAT, name = name.to_string())}</text>
        });
        let mut disclosure =
            if d.options["chatbox"] == true { consent::DISCLOSURE_CHATBOX } else { consent::DISCLOSURE_VALUE }.to_string();
        if let Some(name) = &d.avatar {
            disclosure = tr!(consent::DISCLOSURE_AVATAR, told = disclosure, name = name).to_string();
        }
        for (title, value) in [
            (consent::HEARD, consent::HEARD_VALUE.to_string()),
            (consent::DESTINATION, format!("{} · {}", d.ready.destination, d.model)),
            (consent::DISCLOSURE, disclosure),
            (consent::ANSWER, consent::ANSWER_VALUE.to_string()),
            (consent::RECORDS, consent::RECORDS_VALUE.to_string()),
            (consent::STOP, consent::STOP_VALUE.to_string()),
        ] {
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{title.to_string()}</text>
                <text class="w-full">{value}</text>
            });
        }
        if cloud {
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{consent::CLOUD.to_string()}</text>
            });
        }
        if button(ui, page, consent::CANCEL, false) {
            self.proxy.review = None;
            return;
        }
        if !d.ready.notice_acknowledged {
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{consent::FIRST_TITLE.to_string()}</text>
            });
            for (check, label) in
                review.checks.iter_mut().zip([consent::CHECK_AUTOMATIC, consent::CHECK_HEARD, consent::CHECK_LIMITS])
            {
                page.tab_stop(&crate::first_run::wrapped_checkbox(ui, theme, check, &label.to_string(), false));
            }
            let receipt = review.receipt();
            if button(ui, page, labels::PROXY_SAVE, receipt.is_none())
                && let Some(version) = receipt
            {
                self.writes.send_command(
                    link,
                    ACK,
                    CoreCommand::SetTalkAiProxyNoticeAck(Option::<TalkAiProxyNoticeAckInput>::from_request(&json!(version))),
                );
                self.proxy.invalidate();
            }
            return;
        }
        page.tab_stop(&crate::first_run::wrapped_checkbox(ui, theme, &mut review.mic, &labels::PROXY_ACK.to_string(), false));
        if button(ui, page, consent::AGREE, !review.mic)
            && let Some(consent) = review.consent()
        {
            link.start_talk_ai(consent);
            self.proxy.invalidate();
            self.reset_answers();
        }
    }
}

fn recommendation(models: &ModelDownloads, asr: &Value, language: &str) -> Option<String> {
    use astarot_i18n::keys::recommended;
    let lang = language.split(['-', '_']).next()?;
    let model = models.models().iter().find(|m| m.target == "asr" && m.talk_ai_languages.iter().any(|l| l == lang))?;
    let path = asr["listening_model"].as_str().filter(|p| !p.is_empty()).or_else(|| asr["model"].as_str()).unwrap_or_default();
    let current = models.find_by_path("asr", path).is_some_and(|m| m.id == model.id);
    let label = if current { labels::PROXY_RECOMMENDED } else { recommended::OTHER };
    Some(format!(
        "{} · {}\n{} {}",
        p::listening_model::LABEL,
        label.message().arg("name", &model.name),
        recommended::reason::TALK_AI,
        recommended::ADVICE
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn details(version: i64, acknowledged: bool) -> Details {
        Details {
            ready: Readiness {
                backend: "local".into(),
                destination: "http://localhost/v1".into(),
                missing: vec![],
                notice_version: version,
                notice_acknowledged: acknowledged,
            },
            names: vec!["Mio".into()],
            note: String::new(),
            model: "local".into(),
            options: json!({"chatbox":false}),
            avatar: None,
            epoch: 0,
        }
    }

    #[test]
    fn notice_version_changes_discard_checks_and_saving_is_never_consent() {
        let mut proxy = Proxy::default();
        let mut first = Confirmation::new(details(1, false));
        first.checks = [true, true, false];
        assert_eq!(first.receipt(), None);
        first.checks[2] = true;
        assert_eq!(first.receipt(), Some(1));
        first.mic = true;
        assert!(first.consent().is_none());
        proxy.review = Some(first);
        assert!(proxy.reviewing(&details(1, false)));
        assert!(!proxy.reviewing(&details(2, false)));
        assert!(proxy.review.is_none());
        let mut second = Confirmation::new(details(2, false));
        assert_eq!(second.receipt(), None);
        second.checks = [true; 3];
        assert_eq!(second.receipt(), Some(2));
    }

    #[test]
    fn each_start_requires_fresh_output_consent_for_the_reviewed_destination_and_options() {
        let mut proxy = Proxy::default();
        for change in 0..3 {
            let mut changed = details(1, true);
            let mut review = Confirmation::new(details(1, true));
            assert!(review.receipt().is_none());
            assert!(review.consent().is_none());
            review.mic = true;
            assert!(matches!(
                review.consent(),
                Some(Consent::Proxy { backend: "local", destination: "http://localhost/v1", virtual_mic_ack: true })
            ));
            proxy.review = Some(review);
            match change {
                0 => changed.ready.destination.push_str("/new"),
                1 => changed.options["chatbox"] = true.into(),
                _ => changed.ready.missing.push("talk_proxy_feedback".into()),
            }
            assert!(!proxy.reviewing(&changed));
            assert!(proxy.review.is_none());
        }
    }

    #[test]
    fn listening_recommendation_follows_the_override_or_shared_mic_and_language() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut models = ModelDownloads::default();
        models.set_for_test(
            &json!({"models":[{"id":"other","target":"asr","speech":{"default":false},"profile":{"talk_ai":["ja"]}},
            {"id":"asr","target":"asr","name":"ASR","profile":{"talk_ai":["ja"]}}]}),
            &json!({"downloaded":{"asr":{"model":"/models/dialogue.gguf"}}}),
        );
        let mut asr = json!({"model":"/models/dialogue.gguf","listening_model":""});
        let current = tr!(labels::PROXY_RECOMMENDED, name = "ASR").to_string();
        assert!(recommendation(&models, &asr, "ja-JP").unwrap().contains(&current));
        asr["listening_model"] = "/models/another.gguf".into();
        assert!(!recommendation(&models, &asr, "ja").unwrap().contains(&current));
        assert!(recommendation(&models, &asr, "en").is_none());
    }
}
