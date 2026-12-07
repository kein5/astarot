//! Global hotkey registration boundary.

/// Stable identifier for a registered global hotkey.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HotkeyId(pub String);

/// Key chord specification (e.g. `"Ctrl+Shift+M"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyBinding {
    pub id: HotkeyId,
    pub accelerator: String,
}

/// Errors returned when registering or updating a global hotkey.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyError {
    Unsupported,
    InvalidAccelerator(String),
    AlreadyRegistered(String),
    BackendFailure(String),
}

impl std::fmt::Display for HotkeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("global hotkeys are not available on this platform"),
            Self::InvalidAccelerator(acc) => write!(f, "invalid hotkey accelerator: {acc}"),
            Self::AlreadyRegistered(acc) => write!(f, "hotkey already registered: {acc}"),
            Self::BackendFailure(msg) => write!(f, "hotkey backend error: {msg}"),
        }
    }
}

impl std::error::Error for HotkeyError {}

/// OS global shortcut registration boundary (Win32 `RegisterHotKey` / XDG GlobalShortcuts portal).
pub trait HotkeyService: Send + Sync {
    fn is_supported(&self) -> bool;
    fn register(&self, binding: HotkeyBinding) -> Result<(), HotkeyError>;
    fn unregister(&self, id: &HotkeyId) -> Result<(), HotkeyError>;
    fn unregister_all(&self);
}

/// Receives the id of a hotkey that was pressed, on the hotkey backend's own thread.
pub type HotkeyHandler = std::sync::Arc<dyn Fn(&HotkeyId) + Send + Sync>;

/// The key of a chord, apart from its modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChordKey {
    /// A letter (upper case), a digit, or a symbol as its unshifted key on a US layout.
    Char(char),
    /// F1 to F24.
    Function(u8),
    Space,
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
}

/// A key combination: modifiers and one key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Windows key, or Super.
    pub logo: bool,
    pub key: ChordKey,
}

/// The character a key gives with Shift on a US layout, and the key itself. Older settings
/// stored what Shift typed (`Ctrl+Shift+?`); with Shift in the chord it is read as its key.
const SHIFTED_KEYS: [(char, char); 21] = [
    ('~', '`'), ('!', '1'), ('@', '2'), ('#', '3'), ('$', '4'), ('%', '5'), ('^', '6'), ('&', '7'), ('*', '8'),
    ('(', '9'), (')', '0'), ('_', '-'), ('+', '='), ('{', '['), ('}', ']'), ('|', '\\'), (':', ';'), ('"', '\''),
    ('<', ','), ('>', '.'), ('?', '/'),
];

/// The symbols that are a key of their own on a US layout.
const SYMBOL_KEYS: [char; 11] = ['`', '-', '=', '[', ']', '\\', ';', '\'', ',', '.', '/'];

impl Chord {
    /// Reads the key names the settings store for a hotkey (`HOTKEYS`): the modifiers `Ctrl`,
    /// `Shift`, `Alt`, `Super` (or `Meta`) in any order, and exactly one other key, named as the
    /// settings screen records it (`Q`, `1`, `/`, `Space`, `Enter`, `ArrowUp`, `F5`).
    pub fn from_keys<S: AsRef<str>>(keys: &[S]) -> Result<Self, HotkeyError> {
        let invalid = || HotkeyError::InvalidAccelerator(keys.iter().map(AsRef::as_ref).collect::<Vec<_>>().join("+"));
        let shift = keys.iter().any(|name| name.as_ref() == "Shift");
        let mut chord = Chord { ctrl: false, alt: false, shift: false, logo: false, key: ChordKey::Space };
        let mut key = None;
        for name in keys {
            match name.as_ref() {
                "Ctrl" | "Control" => chord.ctrl = true,
                "Shift" => chord.shift = true,
                "Alt" => chord.alt = true,
                "Super" | "Meta" => chord.logo = true,
                other if key.is_none() => key = Some(Self::key(other, shift).ok_or_else(invalid)?),
                // A second key that is not a modifier.
                _ => return Err(invalid()),
            }
        }
        chord.key = key.ok_or_else(invalid)?;
        Ok(chord)
    }

    /// Reads an accelerator written with `+` between the key names (`Ctrl+Shift+M`). A chord
    /// whose key is `+` itself is written with Shift and `=`, as the settings store it.
    pub fn parse(accelerator: &str) -> Result<Self, HotkeyError> {
        let names: Vec<&str> = accelerator.split('+').map(str::trim).collect();
        if names.iter().any(|name| name.is_empty()) {
            return Err(HotkeyError::InvalidAccelerator(accelerator.to_owned()));
        }
        Self::from_keys(&names)
    }

    fn key(name: &str, shift: bool) -> Option<ChordKey> {
        let mut characters = name.chars();
        if let (Some(character), None) = (characters.next(), characters.next()) {
            let character = match SHIFTED_KEYS.iter().find(|(typed, _)| shift && *typed == character) {
                Some((_, key)) => *key,
                None => character,
            };
            return match character {
                ' ' => Some(ChordKey::Space),
                c if c.is_ascii_alphabetic() => Some(ChordKey::Char(c.to_ascii_uppercase())),
                c if c.is_ascii_digit() || SYMBOL_KEYS.contains(&c) => Some(ChordKey::Char(c)),
                _ => None,
            };
        }
        Some(match name {
            "Space" => ChordKey::Space,
            "Enter" => ChordKey::Enter,
            "Tab" => ChordKey::Tab,
            "Escape" => ChordKey::Escape,
            "Backspace" => ChordKey::Backspace,
            "Delete" => ChordKey::Delete,
            "Insert" => ChordKey::Insert,
            "Home" => ChordKey::Home,
            "End" => ChordKey::End,
            "PageUp" => ChordKey::PageUp,
            "PageDown" => ChordKey::PageDown,
            "ArrowUp" => ChordKey::ArrowUp,
            "ArrowDown" => ChordKey::ArrowDown,
            "ArrowLeft" => ChordKey::ArrowLeft,
            "ArrowRight" => ChordKey::ArrowRight,
            function => {
                let number: u8 = function.strip_prefix('F')?.parse().ok()?;
                // No leading zero, no sign: `F05` and `F+5` are not key names.
                ((1..=24).contains(&number) && function[1..] == number.to_string()).then_some(ChordKey::Function(number))?
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(key: ChordKey) -> Chord {
        Chord { ctrl: false, alt: false, shift: false, logo: false, key }
    }

    #[test]
    fn the_settings_key_names_make_a_chord_in_any_order() {
        assert_eq!(Chord::from_keys(&["Ctrl", "Q"]), Ok(Chord { ctrl: true, ..chord(ChordKey::Char('Q')) }));
        assert_eq!(
            Chord::from_keys(&["q", "Shift", "Alt", "Super"]),
            Ok(Chord { alt: true, shift: true, logo: true, ..chord(ChordKey::Char('Q')) })
        );
        assert_eq!(Chord::from_keys(&["Meta", "1"]), Ok(Chord { logo: true, ..chord(ChordKey::Char('1')) }));
        assert_eq!(Chord::parse("Ctrl+Shift+M"), Ok(Chord { ctrl: true, shift: true, ..chord(ChordKey::Char('M')) }));
        assert_eq!(Chord::parse("Control + F12"), Ok(Chord { ctrl: true, ..chord(ChordKey::Function(12)) }));
    }

    #[test]
    fn named_keys_and_symbols_are_read_as_the_settings_screen_records_them() {
        for (name, key) in [
            ("Space", ChordKey::Space),
            (" ", ChordKey::Space),
            ("Enter", ChordKey::Enter),
            ("ArrowLeft", ChordKey::ArrowLeft),
            ("PageDown", ChordKey::PageDown),
            ("F1", ChordKey::Function(1)),
            ("F24", ChordKey::Function(24)),
            ("/", ChordKey::Char('/')),
            ("`", ChordKey::Char('`')),
        ] {
            assert_eq!(Chord::from_keys(&["Alt", name]), Ok(Chord { alt: true, ..chord(key) }), "{name:?}");
        }
        // With Shift, what Shift typed is read as its key; without Shift it is no key.
        assert_eq!(
            Chord::from_keys(&["Ctrl", "Shift", "?"]),
            Ok(Chord { ctrl: true, shift: true, ..chord(ChordKey::Char('/')) })
        );
        assert!(Chord::from_keys(&["Ctrl", "?"]).is_err());
    }

    #[test]
    fn what_is_not_one_key_with_its_modifiers_is_refused() {
        for keys in [&["Ctrl", "Shift"][..], &["Q", "W"], &[], &["Ctrl", "F25"], &["Ctrl", "F0"], &["Ctrl", "F05"], &["Ctrl", "Hyper"], &["é"]] {
            assert!(matches!(Chord::from_keys(keys), Err(HotkeyError::InvalidAccelerator(_))), "{keys:?}");
        }
        assert!(Chord::parse("Ctrl++").is_err());
        assert!(Chord::parse("").is_err());
        assert_eq!(Chord::parse("Ctrl+Q+W"), Err(HotkeyError::InvalidAccelerator("Ctrl+Q+W".into())));
    }
}