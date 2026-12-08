//! The pages of the settings against a running core: a row's change reaches the core and is
//! saved, a refusal is said in words, and a page asks nothing that its settings rule out.
//!
//! The core runs in-process with stand-ins (`support`): no audio device, a fake VR, and settings
//! that send nothing to a VRChat that may run on this PC.

mod support;

use std::time::Instant;

use astarot_core::config::keys;
use astarot_ui::core_link::endpoint;
use astarot_ui::vrchat_page::{Presence, VrchatPage};
use support::{Run, TIMEOUT, eventually};

// ------------------------------------------------------------------------- the VRChat page

#[test]
fn a_switch_of_the_vrchat_page_is_saved_by_the_core_and_a_refusal_is_said() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    let mut page = VrchatPage::new();
    page.poll(link, config, Instant::now());

    // A plain switch: the core saves the other value, and the row is free again.
    assert!(!config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES), "off by default");
    let row = "vrchat.send_only_translated_messages";
    assert!(page.writes_mut().send(link, row, &endpoint::set_enabled("send_only_translated_messages", true), None));
    assert!(page.writes_mut().is_pending(row));
    assert!(!page.writes_mut().send(link, row, &endpoint::set_enabled("send_only_translated_messages", false), None), "no second change while one is on its way");
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(row)
    });
    assert!(config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES));
    assert_eq!(page.writes_mut().refusal(row), None);

    // The mute sync needs OSCQuery, which these settings have off: the core refuses, the row
    // says why in words, and the setting stays as it was.
    let sync = "vrchat.vrc_mic_mute_sync";
    assert!(page.writes_mut().send(link, sync, &endpoint::set_enabled("vrc_mic_mute_sync", true), None));
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(sync)
    });
    assert!(!config.read(keys::VRC_MIC_MUTE_SYNC), "refused, so it stays off");
    let words = page.writes_mut().refusal(sync).expect("the refusal is said").to_owned();
    assert!(!words.is_empty() && !words.contains("VRC_MIC_MUTE_SYNC_OSC_DISABLED"), "in words, not by its code: {words}");
    // Another row's refusal is not this one's.
    assert_eq!(page.writes_mut().refusal(row), None);
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn vrchat_is_not_looked_for_while_the_settings_rule_the_check_out() {
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    let mut page = VrchatPage::new();

    // These settings have sending off: the readout says so, and the core is asked nothing.
    assert_eq!(page.poll(link, config, Instant::now()), None, "no look is due");
    assert_eq!(page.presence(config), Presence::SendingOff);
    // What the core said of OSC reception while it started is read from its own lines: with
    // OSCQuery off it is not ready, and the mute sync says that it cannot be used. The core
    // says it from a thread of its own, which may end after the start-up has.
    eventually("the core says whether OSC reception is ready", || {
        page.poll(link, config, Instant::now());
        page.reception().ready.is_some()
    });
    assert_eq!(page.reception().ready, Some(false), "{:?}", page.reception());
    assert!(page.reception().blocks_mute_sync().is_some());

    // With sending on, the check itself still rules it out here: OSCQuery is off.
    config.write(keys::SEND_MESSAGE_TO_VRC, true).expect("the setting is saved");
    assert_eq!(page.poll(link, config, Instant::now()), None);
    assert_eq!(page.presence(config), Presence::OscQueryOff);
    config.write(keys::VRCHAT_PRESENCE_CHECK, false).expect("the setting is saved");
    assert_eq!(page.presence(config), Presence::CheckOff);
    config.write(keys::SEND_MESSAGE_TO_VRC, false).expect("the setting is saved");
    assert!(link.shutdown(TIMEOUT));
}
