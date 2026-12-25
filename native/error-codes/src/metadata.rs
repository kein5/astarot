//! What the table in [`crate::codes`] says about each code.

use crate::UiErrorCode;

/// How a code reaches the UI: the HTTP-like status of the answer that carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusClass {
    /// 400: the request cannot be done as asked, or a feature turned itself off. The full error
    /// body ([`Family::Reply`]) is always answered with it, and so is a [`Family::Refusal`] whose
    /// row says so.
    BadRequest,
    /// 409: the request may pass once the state changes, such as a download that is running or
    /// settings that changed meanwhile ([`Family::Refusal`]).
    Conflict,
    /// 403: the sender may not ask for it, such as a request that names an origin that is none of
    /// the app's windows ([`Family::Refusal`], #1796).
    Forbidden,
    /// Not the answer to a request. A feature that was running failed: the code goes out in a
    /// notification or a state the UI reads, and to the usage events ([`Family::Failure`]). Or a
    /// feature's state says how it is: the code is in the state or beside a successful answer, and
    /// not a usage event ([`Family::State`]).
    Event,
}

impl StatusClass {
    /// The status of the answer, or `None` for a code that is not an answer.
    pub const fn http_status(self) -> Option<u16> {
        match self {
            StatusClass::BadRequest => Some(400),
            StatusClass::Conflict => Some(409),
            StatusClass::Forbidden => Some(403),
            StatusClass::Event => None,
        }
    }
}

/// The `category` of the full error body: which part of the app a code is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Auth,
    Connection,
    Device,
    General,
    Model,
    ObsBrowserSource,
    Ocr,
    Transcription,
    Translation,
    Validation,
    Vrc,
    Websocket,
    Weight,
}

impl Category {
    pub const fn as_str(self) -> &'static str {
        match self {
            Category::Auth => "auth",
            Category::Connection => "connection",
            Category::Device => "device",
            Category::General => "general",
            Category::Model => "model",
            Category::ObsBrowserSource => "obs_browser_source",
            Category::Ocr => "ocr",
            Category::Transcription => "transcription",
            Category::Translation => "translation",
            Category::Validation => "validation",
            Category::Vrc => "vrc",
            Category::Websocket => "websocket",
            Category::Weight => "weight",
        }
    }
}

/// The `severity` of the full error body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Severity {
    Warning,
    Error,
    Critical,
}

impl Severity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Severity::Warning => "warning",
            Severity::Error => "error",
            Severity::Critical => "critical",
        }
    }
}

/// The voice feature a [`Family::Failure`] code belongs to. A feature reports a failure by its
/// own code when the code is one of its own, and by its [`Area::other`] code otherwise
/// (`REPORTED_FAILURES` of the Python backend).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Area {
    /// The speech.cpp servers of recognition and speech.
    SpeechServer,
    /// The voice changer (RVC) and the source bridge it plays through.
    VoiceConversion,
    /// Realtime speech recognition.
    Realtime,
    /// Text to speech: the requests and the playback.
    Tts,
}

impl Area {
    pub const ALL: [Area; 4] = [Area::SpeechServer, Area::VoiceConversion, Area::Realtime, Area::Tts];

    /// The name the features report under.
    pub const fn as_str(self) -> &'static str {
        match self {
            Area::SpeechServer => "speech_server",
            Area::VoiceConversion => "voice_conversion",
            Area::Realtime => "realtime",
            Area::Tts => "tts",
        }
    }

    pub fn from_name(name: &str) -> Option<Area> {
        Area::ALL.into_iter().find(|area| area.as_str() == name)
    }

    /// The code reported for a failure that is not one of the area's codes. Speech has none:
    /// such a failure is not reported.
    pub const fn other(self) -> Option<UiErrorCode> {
        match self {
            Area::SpeechServer => Some(UiErrorCode::SpeechServerFailedOther),
            Area::VoiceConversion => Some(UiErrorCode::VoiceConversionFailedOther),
            Area::Realtime => Some(UiErrorCode::RealtimeFailedOther),
            Area::Tts => None,
        }
    }
}

/// The full error body's fields that come from the code (`docs/spec/reference/error-codes.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Body {
    pub category: Category,
    pub severity: Severity,
    /// Whether the user has to do something (the specification's 要/不要).
    pub user_action_required: bool,
    /// The English `message`, unless the answer gives its own. The UI often shows the text of
    /// `locales/` instead.
    pub default_message: &'static str,
}

/// Which kind of code it is, and what that kind carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Answered with the full error body (`{"error_code", "message", "data", "details",
    /// "category", "severity"}`) and listed in `docs/spec/reference/error-codes.md`, in the order
    /// of the table.
    Reply(Body),
    /// A failure of a running voice feature, counted in the usage events by its area. The UI
    /// picks its own text for it, which differs between the features that show it.
    Failure(Area),
    /// A refusal the core answers with only the code (`{"error_code"}`), which the UI explains
    /// with its own text. Not a usage event. Its row gives the status it is answered with:
    /// [`StatusClass::Conflict`] (409) when the request may pass once the state changes,
    /// [`StatusClass::BadRequest`] (400) when it cannot be done as asked,
    /// [`StatusClass::Forbidden`] (403) when the window that sent it may not ask for it.
    Refusal,
    /// What a feature's state says, or a warning beside a successful answer, such as a list the
    /// core could not read or a check's result (#1796). No answer carries it alone, so it has no
    /// status ([`StatusClass::Event`]), and it is not a usage event: it says how a feature is,
    /// not that something failed. The UI picks its own text for it.
    State,
}

/// Everything the table says about one code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metadata {
    /// The string on the wire: in answers, notifications and usage events. It never changes
    /// (decision 5 of the 2026-11-29 design plan).
    pub wire: &'static str,
    pub status_class: StatusClass,
    /// Whether the code is sent as a usage event. False for a code that answers an expected
    /// state rather than a failure.
    pub reported_to_telemetry: bool,
    pub family: Family,
    /// The voice feature the code is about: a [`Family::Failure`]'s area, or the one the row of a
    /// refusal or a state names. `None` for a code that is about no one voice feature, and for a
    /// reply, whose [`Category`] says the part of the app.
    pub feature: Option<Area>,
}
