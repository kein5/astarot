//! A transient view of the core's record. A notification invalidates the read,
//! so a late notification cannot restore text that has since been cleared.
use super::*;
use crate::core_link::talk_ai::Mode;
use text::proxy::transcript as words;

pub(crate) const CLEAR: &str = "/set/data/talk_ai_proxy_clear_transcript";

#[derive(Default)]
pub(super) struct Transcript {
    open: bool,
    read: Read,
    clear: RequestSlot,
    revision: Option<(u64, u64)>,
    error: Option<String>,
}

fn line(entry: &Value) -> String {
    use words::outcome;
    let who = if entry["role"] == "proxy" {
        words::PROXY.to_string()
    } else if let Some(speaker) = entry["speaker"].as_str().filter(|s| !s.is_empty()) {
        tr!(words::HEARD_SPEAKER, speaker = speaker).to_string()
    } else {
        words::HEARD.to_string()
    };
    let outcome = match entry["outcome"].as_str() {
        Some("spoken") => Some(outcome::SPOKEN),
        Some("interrupted") => Some(outcome::INTERRUPTED),
        Some("yielded") => Some(outcome::YIELDED),
        Some("muted") => Some(outcome::MUTED),
        Some("blocked") => Some(outcome::BLOCKED),
        _ => None,
    };
    let text = entry["text"].as_str().unwrap_or_default();
    match outcome {
        Some(result) => format!("{who} · {result} — {text}"),
        None => format!("{who} — {text}"),
    }
}

impl Transcript {
    pub(super) fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: &CoreLink) {
        segal_cpui::view!(ui, theme, {
            <setting_group title={&words::TITLE.to_string()}>
                {
                    let toggle = if self.open { words::HIDE } else { words::SHOW };
                    let toggled = page.row(ui, rows::PROXY_TRANSCRIPT, 0.0, |ui, page| {
                        let response = ui.button(toggle.to_string()).response();
                        page.reveal_target(ui, rows::PROXY_TRANSCRIPT, &response);
                        response.clicked()
                    });
                    if toggled {
                        if self.open {
                            *self = Self::default();
                        } else {
                            self.open = true;
                        }
                    }
                    if self.open {
                        self.contents(ui, theme, page, link);
                    }
                }
            </setting_group>
        });
    }

    fn contents(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: &CoreLink) {
        let (revision, speaking) = link.proxy_updates();
        let current = (link.backend().core().delivery_epoch(), revision);
        if let Some(reply) = self.clear.poll(link) {
            self.error = reply.outcome.err().map(|e| refusal_words(&e, CLEAR));
            self.revision = None;
        }
        if !self.clear.is_pending() && self.revision != Some(current) {
            self.read.request(link, CoreCommand::GetTalkAiProxyTranscript);
            self.revision = Some(current);
        }
        self.read.poll(link);
        let view = link.talk_ai();
        let active = view.mode == Some(Mode::Proxy) && view.phase == Phase::Ready;
        segal_cpui::view!(ui, theme, {
            <status_readout tone={ReadoutTone::Info} message={&words::DESC.to_string()} />
        });
        if let Some(error) = self.error.as_ref().or(self.read.error.as_ref()) {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Failed} message={error} />
            });
        }
        let Some(entries) = self.read.value["entries"].as_array() else { return };
        let silent = self.read.value["silent"].as_u64().unwrap_or_default();
        let summary = tr!(words::STATUS, count = entries.len(), silent = silent).to_string();
        segal_cpui::view!(ui, theme, {
            <text class="w-full">{&summary}</text>
        });
        let lines: Vec<_> = entries.iter().map(line).collect();
        if actions(ui, theme, &lines, silent, |button| page.tab_stop(button)) && !self.clear.is_pending() {
            self.read = Read::default();
            self.clear.send_command(link, CoreCommand::ClearTalkAiProxyTranscript);
            return;
        }
        if silent > 0 {
            ui.text(tr!(words::SILENT, count = silent).to_string()).w_fill();
        } else if lines.is_empty() {
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{words::EMPTY.to_string()}</text>
            });
        }
        for row in lines {
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{row}</text>
            });
        }
        if active && speaking {
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{words::typing::HEARD.to_string()}</text>
            });
        }
        if active && view.proxy_state.as_deref() == Some("thinking") {
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{words::typing::PROXY.to_string()}</text>
            });
        }
    }
}

fn actions(ui: &mut Ui<'_>, theme: &SegalTheme, lines: &[String], silent: u64, mut tab: impl FnMut(&cpui::Response)) -> bool {
    let mut clear = false;
    segal_cpui::view!(ui, theme, {
        <row class="w-full flex-wrap gap-[6]">
            {
                let mut clicked = |ui: &mut Ui<'_>, label: Key, disabled: bool| {
                    let response = ui.button(label.to_string()).disabled(disabled).response();
                    if !disabled {
                        tab(&response);
                    }
                    !disabled && response.clicked()
                };
                if clicked(ui, words::COPY, lines.is_empty()) {
                    ui.copy_text(&lines.join("\n"));
                }
                clear = clicked(ui, words::CLEAR, lines.is_empty() && silent == 0);
            }
        </row>
    });
    use astarot_i18n::keys::cpui::safeguard;
    if clear {
        ui.open_dialog(CLEAR);
    }
    crate::confirm::ask(
        ui, theme, CLEAR, &safeguard::CLEAR.to_string(),
        Some(&safeguard::CLEAR_SCOPE.to_string()), &words::CLEAR.to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct Host {
        lines: Vec<String>,
        cleared: bool,
    }

    impl App for Host {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.cleared |= actions(ui, &SegalTheme::lilac(), &self.lines, 1, |_| {});
        }
    }

    #[test]
    fn proxy_copy_and_clear_are_separate_keyboard_actions() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(320., 160., 1.).unwrap();
            let mut host = Host {
                lines: vec![
                    line(&json!({"role":"heard","speaker":"A","text":"one"})),
                    line(&json!({"role":"proxy","text":"two","outcome":"yielded"})),
                ],
                cleared: false,
            };
            for _ in 0..3 {
                assert!(ctx.frame(&mut target, &mut host).clipboard.is_none());
            }
            ctx.input.keys.push(cpui::Key::Tab);
            let _ = ctx.frame(&mut target, &mut host);
            ctx.input.keys.push(cpui::Key::Enter);
            let copied = ctx.frame(&mut target, &mut host).clipboard.unwrap();
            let who = tr!(words::HEARD_SPEAKER, speaker = "A").to_string();
            assert_eq!(copied, format!("{who} — one\n{} · {} — two", words::PROXY, words::outcome::YIELDED));
            assert!(!host.cleared);
            for key in [cpui::Key::Tab, cpui::Key::Enter] {
                ctx.input.keys.push(key);
                assert!(ctx.frame(&mut target, &mut host).clipboard.is_none());
            }
            assert!(!host.cleared);
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut host);
            }
            for key in [cpui::Key::Tab, cpui::Key::Enter] {
                ctx.input.keys.push(key);
                assert!(ctx.frame(&mut target, &mut host).clipboard.is_none());
            }
            assert!(host.cleared);
        }
    }
}
