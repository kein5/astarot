//! Realtime recognition on a speech.cpp server (#288): the caption events, the session that
//! streams one endpoint, the delivery of its captions and finals, and the codes they fail with.

pub mod code;
pub mod delivery;
pub mod events;
pub mod session;

pub use code::Code;
pub use delivery::{Admission, Delivery};
pub use events::Update;
pub use session::{AuthKey, Limits, Options, Session};
