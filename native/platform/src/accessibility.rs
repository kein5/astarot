//! OS accessibility preferences (reduced motion, etc.).

/// Reads OS-level accessibility preferences that CPUI does not query itself (as of cpui 0.1.4).
pub trait AccessibilityService: Send + Sync {
    /// Returns `true` when the user or OS requests reduced UI animations.
    fn prefers_reduced_motion(&self) -> bool;
}

/// Minimal OS-backed implementation.
///
/// On Windows, queries `SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION)`.
/// On Linux, reads the desktop's settings from the XDG desktop portal (see [`MotionSettings`]),
/// and returns `false` when they cannot be read.
/// On other platforms, returns `false`.
/// `ASTAROT_REDUCED_MOTION=1` requests reduced motion on every platform.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsAccessibility;

impl AccessibilityService for OsAccessibility {
    fn prefers_reduced_motion(&self) -> bool {
        if std::env::var("ASTAROT_REDUCED_MOTION").as_deref() == Ok("1") {
            return true;
        }
        os_prefers_reduced_motion()
    }
}

#[cfg(windows)]
fn os_prefers_reduced_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut client_area_animation: i32 = 1;
    // SAFETY: `client_area_animation` is a valid aligned `BOOL` (`i32`) out-parameter for
    // `SPI_GETCLIENTAREAANIMATION` as documented by Win32 `SystemParametersInfoW`.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            std::ptr::from_mut(&mut client_area_animation).cast(),
            0,
        )
    };
    ok != 0 && client_area_animation == 0
}

#[cfg(target_os = "linux")]
fn os_prefers_reduced_motion() -> bool {
    linux::prefers_reduced_motion()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn os_prefers_reduced_motion() -> bool {
    false
}

/// The portal's own setting: `reduced-motion` (`u`), 0 for no preference and 1 for reduced motion.
const APPEARANCE: &str = "org.freedesktop.appearance";
const REDUCED_MOTION: &str = "reduced-motion";
/// GNOME's setting (`b`), which GTK 3 and so WebKitGTK's `prefers-reduced-motion` follow as
/// `gtk-enable-animations`. Other desktops that configure GTK apps keep it in step.
const GNOME_INTERFACE: &str = "org.gnome.desktop.interface";
const ENABLE_ANIMATIONS: &str = "enable-animations";
/// The `[KDE]` group of Plasma's `kdeglobals`, whose values the portal gives as text. An animation
/// speed of 0 turns the animations off.
const KDE_GLOBALS: &str = "org.kde.kdeglobals.KDE";
const ANIMATION_DURATION_FACTOR: &str = "AnimationDurationFactor";

/// The namespaces of `org.freedesktop.portal.Settings` that hold a motion setting.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const MOTION_NAMESPACES: [&str; 3] = [APPEARANCE, GNOME_INTERFACE, KDE_GLOBALS];

/// Whether a setting of the portal is one of the three motion settings.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_motion_setting(namespace: &str, key: &str) -> bool {
    matches!(
        (namespace, key),
        (APPEARANCE, REDUCED_MOTION) | (GNOME_INTERFACE, ENABLE_ANIMATIONS) | (KDE_GLOBALS, ANIMATION_DURATION_FACTOR)
    )
}

/// A value of a desktop setting, reduced to what the motion settings use.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum SettingValue {
    Bool(bool),
    Number(f64),
    Text(String),
    /// Any other type: an array, a tuple and so on.
    Other,
}

/// What the desktop's settings say about motion, each `None` until a usable value is read.
///
/// Three settings are read from the XDG desktop portal (`org.freedesktop.portal.Settings`), and
/// motion is reduced when any of them asks for it:
///
/// - `org.freedesktop.appearance` `reduced-motion`, on portals that have it
/// - `org.gnome.desktop.interface` `enable-animations` (GNOME and the desktops that follow it)
/// - `org.kde.kdeglobals.KDE` `AnimationDurationFactor` (KDE Plasma)
///
/// A value of an unexpected type is ignored and leaves the earlier answer in place.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct MotionSettings {
    portal_reduced: Option<bool>,
    gnome_animations_off: Option<bool>,
    kde_animations_off: Option<bool>,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl MotionSettings {
    /// Takes one setting, from a read or from a `SettingChanged` signal. Other settings are ignored.
    fn apply(&mut self, namespace: &str, key: &str, value: &SettingValue) {
        match (namespace, key) {
            (APPEARANCE, REDUCED_MOTION) => {
                // Unknown numbers mean no preference, as the portal's documentation says.
                if let SettingValue::Number(number) = value {
                    self.portal_reduced = Some(*number == 1.0);
                }
            }
            (GNOME_INTERFACE, ENABLE_ANIMATIONS) => {
                if let SettingValue::Bool(enabled) = value {
                    self.gnome_animations_off = Some(!enabled);
                }
            }
            (KDE_GLOBALS, ANIMATION_DURATION_FACTOR) => {
                let factor = match value {
                    SettingValue::Number(number) => Some(*number),
                    SettingValue::Text(text) => text.trim().parse::<f64>().ok(),
                    SettingValue::Bool(_) | SettingValue::Other => None,
                };
                if let Some(factor) = factor.filter(|factor| !factor.is_nan()) {
                    self.kde_animations_off = Some(factor <= 0.0);
                }
            }
            _ => {}
        }
    }

    /// Whether any of the settings asks for less motion. `false` when none was read.
    fn reduced(&self) -> bool {
        [
            self.portal_reduced,
            self.gnome_animations_off,
            self.kde_animations_off,
        ]
        .contains(&Some(true))
    }
}

/// Reads the motion settings from the XDG desktop portal and follows their changes.
#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;
    use std::future::{Future, poll_fn};
    use std::pin::Pin;
    use std::task::Poll;
    use std::sync::Once;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{SyncSender, sync_channel};
    use std::time::Duration;

    use zbus::export::futures_core::Stream;
    use zbus::{Connection, MatchRule, MessageStream, OwnedVariant, Variant};

    use super::{MOTION_NAMESPACES, MotionSettings, SettingValue, is_motion_setting};

    const PORTAL: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const SETTINGS: &str = "org.freedesktop.portal.Settings";

    /// Longest the first call waits for the portal's answer, so a slow or missing portal does not
    /// hold up the first window. A later answer still reaches the calls after it.
    const FIRST_READ: Duration = Duration::from_millis(200);

    /// The latest answer; `false` until the portal answers, and when there is no portal.
    static REDUCED: AtomicBool = AtomicBool::new(false);

    pub(super) fn prefers_reduced_motion() -> bool {
        static STARTED: Once = Once::new();
        STARTED.call_once(|| {
            let (first_read, answered) = sync_channel::<()>(1);
            let spawned = std::thread::Builder::new()
                .name("astarot-motion-setting".to_string())
                .spawn(move || {
                    // Ends without a session bus, and when the bus disconnects. The last answer
                    // stays. Without a portal it waits for one to tell of a change.
                    let _ = zbus::block_on(follow(first_read));
                });
            if spawned.is_ok() {
                // An error is the time limit, or the thread ending without an answer.
                let _ = answered.recv_timeout(FIRST_READ);
            }
        });
        REDUCED.load(Ordering::Relaxed)
    }

    /// Subscribes to the changes, reads the settings, and reads them again after each change.
    ///
    /// A change is only a prompt to read again, and its own value is not taken: the portal does
    /// not say whether a change that arrives around an answer is older or newer than what the
    /// answer holds.
    async fn follow(first_read: SyncSender<()>) -> zbus::Result<()> {
        let connection = Connection::session().await?;
        // Subscribed before the first read, so that a change after it is not lost.
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(PORTAL)
            .interface(SETTINGS)
            .member("SettingChanged")
            .path(PATH)
            .build()?;
        let mut changes = MessageStream::for_match_rule(rule, &connection, None).await?;
        let mut first_read = Some(first_read);
        loop {
            // Until a read during which no motion setting changed.
            loop {
                let Ok((settings, changed)) = read(&connection, &mut changes).await else {
                    // The read failed (the portal restarts, an answer that cannot be read): the
                    // last answer stays, and the next change reads again. The first call no
                    // longer waits. Without a bus the changes end, and so does this.
                    first_read = None;
                    break;
                };
                REDUCED.store(settings.reduced(), Ordering::Relaxed);
                if let Some(first_read) = first_read.take() {
                    let _ = first_read.send(());
                }
                if !changed {
                    break;
                }
            }
            // Until the next change of a motion setting.
            loop {
                match poll_fn(|cx| Pin::new(&mut changes).poll_next(cx)).await {
                    None => return Ok(()),
                    Some(Ok(change)) if changes_motion(&change) => break,
                    Some(_) => {}
                }
            }
        }
    }

    /// Reads the motion settings, and says whether one of them changed meanwhile.
    ///
    /// The changes are taken while the answer is awaited: the subscription hears every setting of
    /// the portal, and a full queue of changes would hold up the connection, and so the answer,
    /// for good.
    async fn read(connection: &Connection, changes: &mut MessageStream) -> zbus::Result<(MotionSettings, bool)> {
        let mut changed = false;
        let namespaces = (MOTION_NAMESPACES.as_slice(),);
        let mut call = std::pin::pin!(connection.call_method(
            Some(PORTAL),
            PATH,
            Some(SETTINGS),
            "ReadAll",
            &namespaces,
        ));
        let reply = poll_fn(|cx| {
            while let Poll::Ready(Some(change)) = Pin::new(&mut *changes).poll_next(cx) {
                changed |= change.is_ok_and(|change| changes_motion(&change));
            }
            call.as_mut().poll(cx)
        })
        .await?;
        let body = reply.body();
        let read: HashMap<String, HashMap<String, OwnedVariant>> = body.deserialize()?;
        let mut settings = MotionSettings::default();
        for (namespace, values) in &read {
            for (key, value) in values {
                settings.apply(namespace, key, &setting_value(value));
            }
        }
        Ok((settings, changed))
    }

    /// Whether a `SettingChanged` signal names one of the motion settings.
    fn changes_motion(change: &zbus::Message) -> bool {
        let body = change.body();
        body.deserialize::<(&str, &str, Variant<'_>)>()
            .is_ok_and(|(namespace, key, _)| is_motion_setting(namespace, key))
    }

    /// The deprecated `Read` wraps its value in a second variant; any nesting is unwrapped.
    fn setting_value(value: &Variant<'_>) -> SettingValue {
        match value {
            Variant::Variant(inner) => setting_value(inner),
            Variant::Bool(value) => SettingValue::Bool(*value),
            Variant::U8(value) => SettingValue::Number(f64::from(*value)),
            Variant::I16(value) => SettingValue::Number(f64::from(*value)),
            Variant::U16(value) => SettingValue::Number(f64::from(*value)),
            Variant::I32(value) => SettingValue::Number(f64::from(*value)),
            Variant::U32(value) => SettingValue::Number(f64::from(*value)),
            // Wider than `f64` holds exactly, but only 0 and 1 matter here.
            Variant::I64(value) => SettingValue::Number(*value as f64),
            Variant::U64(value) => SettingValue::Number(*value as f64),
            Variant::F64(value) => SettingValue::Number(*value),
            Variant::Str(value) => SettingValue::Text(value.as_str().to_string()),
            _ => SettingValue::Other,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn portal_values_convert_to_setting_values() {
            assert_eq!(
                setting_value(&Variant::Bool(false)),
                SettingValue::Bool(false)
            );
            assert_eq!(setting_value(&Variant::U32(1)), SettingValue::Number(1.0));
            assert_eq!(setting_value(&Variant::F64(0.5)), SettingValue::Number(0.5));
            assert_eq!(
                setting_value(&Variant::from("0")),
                SettingValue::Text("0".to_string())
            );
            let wrapped = Variant::Variant(Box::new(Variant::Variant(Box::new(Variant::U32(1)))));
            assert_eq!(setting_value(&wrapped), SettingValue::Number(1.0));
            assert_eq!(
                setting_value(&Variant::from(vec!["close", "minimize"])),
                SettingValue::Other
            );
        }

        #[test]
        fn probe_answers_soon_and_keeps_its_answer() {
            // Without a session bus (CI) the answer is `false`; on a desktop it is the setting.
            // Either way the first call returns close to `FIRST_READ`, and later calls at once.
            let started = std::time::Instant::now();
            let first = prefers_reduced_motion();
            assert!(started.elapsed() < FIRST_READ + Duration::from_secs(2));
            let again = std::time::Instant::now();
            let _ = prefers_reduced_motion();
            assert!(again.elapsed() < Duration::from_millis(100));
            if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none()
                && std::env::var_os("XDG_RUNTIME_DIR").is_none()
            {
                assert!(!first, "no session bus: motion is not reduced");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(value: f64) -> SettingValue {
        SettingValue::Number(value)
    }

    fn text(value: &str) -> SettingValue {
        SettingValue::Text(value.to_string())
    }

    fn settings(values: &[(&str, &str, SettingValue)]) -> MotionSettings {
        let mut settings = MotionSettings::default();
        for (namespace, key, value) in values {
            settings.apply(namespace, key, value);
        }
        settings
    }

    #[test]
    fn only_the_three_motion_settings_prompt_a_new_read() {
        assert!(is_motion_setting(APPEARANCE, REDUCED_MOTION));
        assert!(is_motion_setting(GNOME_INTERFACE, ENABLE_ANIMATIONS));
        assert!(is_motion_setting(KDE_GLOBALS, ANIMATION_DURATION_FACTOR));
        // Other settings of the same namespaces change far more often.
        assert!(!is_motion_setting(APPEARANCE, "color-scheme"));
        assert!(!is_motion_setting(GNOME_INTERFACE, "cursor-size"));
        assert!(!is_motion_setting(KDE_GLOBALS, REDUCED_MOTION));
    }

    #[test]
    fn nothing_read_keeps_motion() {
        assert!(!MotionSettings::default().reduced());
    }

    #[test]
    fn portal_reduced_motion_follows_the_documented_values() {
        assert!(settings(&[(APPEARANCE, REDUCED_MOTION, number(1.0))]).reduced());
        assert!(!settings(&[(APPEARANCE, REDUCED_MOTION, number(0.0))]).reduced());
        // "Unknown values should be treated as 0 (no preference)."
        assert!(!settings(&[(APPEARANCE, REDUCED_MOTION, number(2.0))]).reduced());
        assert!(!settings(&[(APPEARANCE, REDUCED_MOTION, number(7.0))]).reduced());
    }

    #[test]
    fn gnome_enable_animations_off_reduces_motion() {
        assert!(
            settings(&[(
                GNOME_INTERFACE,
                ENABLE_ANIMATIONS,
                SettingValue::Bool(false)
            )])
            .reduced()
        );
        assert!(
            !settings(&[(GNOME_INTERFACE, ENABLE_ANIMATIONS, SettingValue::Bool(true))]).reduced()
        );
    }

    #[test]
    fn kde_animation_speed_of_zero_reduces_motion() {
        // xdg-desktop-portal-kde gives the entries of kdeglobals as text.
        for off in ["0", "0.0", " 0 ", "0.000000", "-1"] {
            assert!(
                settings(&[(KDE_GLOBALS, ANIMATION_DURATION_FACTOR, text(off))]).reduced(),
                "{off:?}"
            );
        }
        for on in ["1", "0.5", "0.25", "2.0", "1e-3"] {
            assert!(
                !settings(&[(KDE_GLOBALS, ANIMATION_DURATION_FACTOR, text(on))]).reduced(),
                "{on:?}"
            );
        }
        assert!(settings(&[(KDE_GLOBALS, ANIMATION_DURATION_FACTOR, number(0.0))]).reduced());
        assert!(!settings(&[(KDE_GLOBALS, ANIMATION_DURATION_FACTOR, number(1.0))]).reduced());
    }

    #[test]
    fn values_of_the_wrong_type_are_ignored() {
        let wrong = [
            (APPEARANCE, REDUCED_MOTION, SettingValue::Bool(true)),
            (APPEARANCE, REDUCED_MOTION, text("1")),
            (APPEARANCE, REDUCED_MOTION, SettingValue::Other),
            (GNOME_INTERFACE, ENABLE_ANIMATIONS, number(0.0)),
            (GNOME_INTERFACE, ENABLE_ANIMATIONS, text("false")),
            (GNOME_INTERFACE, ENABLE_ANIMATIONS, SettingValue::Other),
            (
                KDE_GLOBALS,
                ANIMATION_DURATION_FACTOR,
                SettingValue::Bool(false),
            ),
            (KDE_GLOBALS, ANIMATION_DURATION_FACTOR, text("")),
            (KDE_GLOBALS, ANIMATION_DURATION_FACTOR, text("off")),
            (KDE_GLOBALS, ANIMATION_DURATION_FACTOR, text("NaN")),
            (KDE_GLOBALS, ANIMATION_DURATION_FACTOR, number(f64::NAN)),
            (KDE_GLOBALS, ANIMATION_DURATION_FACTOR, SettingValue::Other),
        ];
        for (namespace, key, value) in wrong {
            let read = settings(&[(namespace, key, value.clone())]);
            assert_eq!(
                read,
                MotionSettings::default(),
                "{namespace} {key} {value:?}"
            );
        }
    }

    #[test]
    fn other_settings_are_ignored() {
        let read = settings(&[
            (APPEARANCE, "color-scheme", number(1.0)),
            (APPEARANCE, "contrast", number(1.0)),
            (GNOME_INTERFACE, "cursor-blink", SettingValue::Bool(false)),
            (GNOME_INTERFACE, REDUCED_MOTION, number(1.0)),
            (
                "org.kde.kdeglobals.General",
                ANIMATION_DURATION_FACTOR,
                text("0"),
            ),
            (
                "org.gnome.desktop.a11y",
                ENABLE_ANIMATIONS,
                SettingValue::Bool(false),
            ),
        ]);
        assert_eq!(read, MotionSettings::default());
    }

    #[test]
    fn any_setting_asking_for_less_motion_wins() {
        // A portal with `reduced-motion` and no preference, on a desktop with animations off.
        assert!(
            settings(&[
                (APPEARANCE, REDUCED_MOTION, number(0.0)),
                (
                    GNOME_INTERFACE,
                    ENABLE_ANIMATIONS,
                    SettingValue::Bool(false)
                ),
            ])
            .reduced()
        );
        assert!(
            settings(&[
                (APPEARANCE, REDUCED_MOTION, number(1.0)),
                (GNOME_INTERFACE, ENABLE_ANIMATIONS, SettingValue::Bool(true)),
                (KDE_GLOBALS, ANIMATION_DURATION_FACTOR, text("1")),
            ])
            .reduced()
        );
        assert!(
            !settings(&[
                (APPEARANCE, REDUCED_MOTION, number(0.0)),
                (GNOME_INTERFACE, ENABLE_ANIMATIONS, SettingValue::Bool(true)),
                (KDE_GLOBALS, ANIMATION_DURATION_FACTOR, text("1")),
            ])
            .reduced()
        );
    }

    #[test]
    fn changes_replace_the_earlier_answer() {
        let mut read = settings(&[(GNOME_INTERFACE, ENABLE_ANIMATIONS, SettingValue::Bool(true))]);
        read.apply(
            GNOME_INTERFACE,
            ENABLE_ANIMATIONS,
            &SettingValue::Bool(false),
        );
        assert!(read.reduced());
        // A change of an unexpected type keeps the earlier answer.
        read.apply(GNOME_INTERFACE, ENABLE_ANIMATIONS, &SettingValue::Other);
        assert!(read.reduced());
        read.apply(
            GNOME_INTERFACE,
            ENABLE_ANIMATIONS,
            &SettingValue::Bool(true),
        );
        assert!(!read.reduced());
        read.apply(KDE_GLOBALS, ANIMATION_DURATION_FACTOR, &text("0"));
        assert!(read.reduced());
        read.apply(KDE_GLOBALS, ANIMATION_DURATION_FACTOR, &text("1"));
        assert!(!read.reduced());
    }
}
