//! The pages of the panel that are only read: the log, the notifications and the memory.
use astarot_core::controller::resource_budget::Resource;
use astarot_core::local_time::{self, LocalTime};
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::keys::cpui::resources as memory_text;
use cpui::{IconName, Sizing, Ui};
use segal_cpui::SegalTheme;

use crate::io_log::{IoLog, Kind, Tone};
use crate::notices::{Notice, NoticeTone};
use crate::role_icon::RoleIcon;
use crate::resources_page::{ResourcesSnapshot, build_memory_graph, show_memory};

/// How many entries the panel shows of the log. Nobody reads further back with a stick.
const LOG_ROWS: usize = 60;
/// How many notifications are kept. The oldest give way.
const NOTICES_KEPT: usize = 40;
const ICON: f32 = 16.;

/// An entry of the log as the panel shows it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LogRow {
    kind: Kind,
    time: String,
    text: String,
    translation: String,
    /// What became of it, and whether that needs the user's eye.
    end: Option<(String, Tone)>,
}

/// The end of the log, oldest first, without the notifications, which have a page of their own.
pub(super) fn log_rows(log: &IoLog, now: std::time::Instant) -> Vec<LogRow> {
    let today = local_time::now();
    let spoken = log.entries().iter().rev().filter(|entry| entry.kind != Kind::Notice).take(LOG_ROWS);
    let mut rows: Vec<LogRow> = spoken.map(|entry| LogRow {
        kind: entry.kind,
        time: local_time::log_time(&entry.at, &today),
        text: entry.text.clone(),
        translation: entry.translations.join("\n"),
        end: entry.mark(now).map(|mark| (mark.text, mark.tone)),
    }).collect();
    rows.reverse();
    rows
}

pub(super) fn show_log(ui: &mut Ui<'_>, theme: &SegalTheme, rows: &[LogRow]) {
    let p = theme.palette;
    if rows.is_empty() {
        return nothing(ui, theme, IconName::History, &ng::log::EMPTY.to_string());
    }
    // It stays at its end while lines come, until the stick takes it away from there.
    ui.scroll().w_fill().h_fill().gap(2.).stick_to_end().children(|ui| {
        for row in rows {
            line(ui, theme, row.kind.icon(), p.secondary_text, &row.time, row.end.as_ref(), |ui| {
                // The user reads what the others said in the translation, and what they said
                // themselves in their own words.
                let (first, second) = if row.kind.own() || row.translation.is_empty() { (&row.text, &row.translation) } else { (&row.translation, &row.text) };
                ui.text(first).w_fill().text_size(14.).text_color(p.text);
                if !second.is_empty() {
                    ui.text(second).w_fill().text_size(12.).text_color(p.secondary_text);
                }
            });
        }
    });
}

/// The notifications that came since the app started.
#[derive(Debug, Default)]
pub(super) struct NoticeList {
    rows: Vec<(LocalTime, Notice)>,
    /// Whether one came since the page was last looked at.
    pub unread: bool,
}

impl NoticeList {
    pub fn add(&mut self, notices: impl IntoIterator<Item = Notice>) {
        for notice in notices {
            self.rows.retain(|(_, row)| row.key != notice.key && Some(&row.key) != notice.replaces.as_ref());
            if self.rows.len() == NOTICES_KEPT {
                self.rows.remove(0);
            }
            self.rows.push((local_time::now(), notice));
            self.unread = true;
        }
    }

    /// The rows, newest first.
    pub fn rows(&self) -> Vec<NoticeRow> {
        let today = local_time::now();
        self.rows.iter().rev().map(|(at, notice)| NoticeRow { tone: notice.tone, time: local_time::log_time(at, &today), text: notice.text.clone() }).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NoticeRow {
    tone: NoticeTone,
    time: String,
    text: String,
}

#[cfg(test)]
impl NoticeRow {
    pub fn says(&self, words: &str) -> bool {
        self.text == words
    }

    pub fn contains(&self, words: &str) -> bool {
        self.text.contains(words)
    }
}

pub(super) fn show_notices(ui: &mut Ui<'_>, theme: &SegalTheme, rows: &[NoticeRow]) {
    let p = theme.palette;
    if rows.is_empty() {
        return nothing(ui, theme, IconName::Bell, &ng::NO_NOTIFICATIONS.to_string());
    }
    segal_cpui::view!(ui, theme, {
        <scroll class="w-full h-full gap-[2]">
            {
                for row in rows {
                    let (icon, color) = match row.tone {
                        NoticeTone::Failed => (IconName::Warning, p.state_failed),
                        NoticeTone::Warning => (IconName::Warning, p.state_warning),
                        NoticeTone::Info => (IconName::Info, p.secondary_text),
                        NoticeTone::Success => (IconName::Check, p.secondary_text),
                    };
                    line(ui, theme, icon.into(), color, &row.time, None, |ui| {
                        ui.text(&row.text).w_fill().text_size(14.).text_color(p.text);
                    });
                }
            }
        </scroll>
    });
}

/// One line of a list: what it is, when it came, how it ended, and under that what it says.
fn line(ui: &mut Ui<'_>, theme: &SegalTheme, icon: RoleIcon, color: cpui::Color, time: &str, end: Option<&(String, Tone)>, says: impl FnOnce(&mut Ui<'_>)) {
    let p = theme.palette;
    segal_cpui::view!(ui, theme, {
        <row class="w-full px-[4] py-[6] gap-[10] items-start">
            {
                ui.canvas(ICON, ICON).pointer_events_none().paint(move |painter| icon.paint(painter, cpui::Rect::new(0., 0., ICON, ICON), color));
                segal_cpui::view!(ui, theme, {
                    <col class="w-full gap-[2]">
                        {
                            segal_cpui::view!(ui, theme, {
                                <row class="w-full gap-[8]">
                                    {
                                        ui.text(time).w_fill().text_size(12.).text_color(p.secondary_text);
                                        if let Some((words, tone)) = end {
                                            let color = match tone {
                                                Tone::Plain => p.secondary_text,
                                                Tone::Warning => p.state_warning,
                                                Tone::Failed => p.state_failed,
                                            };
                                            ui.text(words).text_size(12.).text_color(color);
                                        }
                                    }
                                </row>
                            });
                            says(ui);
                        }
                    </col>
                });
            }
        </row>
    });
}

/// A page with nothing on it says so in its middle.
pub(super) fn nothing(ui: &mut Ui<'_>, theme: &SegalTheme, icon: IconName, words: &str) {
    let color = theme.palette.secondary_text;
    segal_cpui::view!(ui, theme, {
        <col class="w-full h-full items-center justify-center gap-[10]">
            {
                ui.canvas(28., 28.).pointer_events_none().paint(move |painter| painter.icon(icon, cpui::Rect::new(0., 0., 28., 28.), color.alpha(0.6)));
                ui.text(words).text_size(14.).text_color(color);
            }
        </col>
    });
}

/// The memory of the GPU, where it has its own, and the main memory.
pub(super) fn show_resources(ui: &mut Ui<'_>, theme: &SegalTheme, snap: &ResourcesSnapshot) {
    let vram = build_memory_graph(snap, theme, Resource::Vram, None);
    let ram = build_memory_graph(snap, theme, Resource::Ram, None);
    if vram.is_none() && ram.is_none() {
        ui.column().w_fill().h_fill().px(4.).children(|ui| show_memory(ui, theme, snap, None, Resource::Vram));
        return;
    }
    segal_cpui::view!(ui, theme, {
        <scroll class="w-full h-full gap-[20]">
            {
                for (title, data, resource) in [(memory_text::SECTION_VRAM, vram, Resource::Vram), (memory_text::SECTION_RAM, ram, Resource::Ram)] {
                    let Some(data) = data else { continue };
                    ui.column().w(Sizing::FILL).px(4.).gap(8.).children(|ui| {
                        segal_cpui::view!(ui, theme, {
                            <text class="text-[14] font-semibold text-default">{title.to_string()}</text>
                        });
                        show_memory(ui, theme, snap, Some(&data), resource);
                    });
                }
            }
        </scroll>
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_link::Push;
    use serde_json::json;

    fn notice(key: &str, text: &str) -> Notice {
        Notice { tone: NoticeTone::Failed, text: text.into(), key: key.into(), sticky: false, replaces: None }
    }

    #[test]
    fn the_log_shows_its_end_oldest_first_and_leaves_the_notifications_out() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut log = IoLog::default();
        let push = |seq: u64, text: &str| Push {
            seq,
            endpoint: "/run/realtime_caption".into(),
            status: 200,
            result: json!({ "source": "mic", "namespace": "c1", "item_id": seq.to_string(), "state": "final", "text": text, "translations": [] }),
        };
        let said: Vec<_> = (1..=LOG_ROWS as u64 + 1).map(|seq| push(seq, &format!("{seq}行目"))).collect();
        log.take_all(&said, &[(5, notice("mic", "失敗しました"))]);
        let rows = log_rows(&log, std::time::Instant::now());
        assert_eq!((rows.len(), rows[0].text.as_str(), rows[LOG_ROWS - 1].text.as_str()), (LOG_ROWS, "2行目", "61行目"));
        assert!(rows.iter().all(|row| row.kind == Kind::Mic));
        assert_eq!(rows[0].end, Some(("処理中…".into(), Tone::Plain)));
        // What it says next is another picture.
        log.take_all(&[push(99, "またね")], &[]);
        assert_ne!(log_rows(&log, std::time::Instant::now()), rows);
    }

    #[test]
    fn a_notification_takes_the_place_of_the_one_it_is_about() {
        let mut list = NoticeList::default();
        list.add([notice("mic", "a"), notice("model", "b"), notice("mic", "c")]);
        let texts = |list: &NoticeList| list.rows().into_iter().map(|row| row.text).collect::<Vec<_>>();
        assert_eq!(texts(&list), ["c", "b"], "the newest stands first");
        assert!(std::mem::take(&mut list.unread));
        list.add([]);
        assert!(!list.unread, "nothing new came");
        list.add([Notice { replaces: Some("model".into()), ..notice("saved", "d") }]);
        assert_eq!(texts(&list), ["d", "c"]);
        for i in 0..=NOTICES_KEPT {
            list.add([notice(&format!("n{i}"), &i.to_string())]);
        }
        assert_eq!((list.rows().len(), texts(&list)[0].as_str()), (NOTICES_KEPT, "40"));
    }
}
