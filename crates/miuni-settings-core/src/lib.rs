//! GTK-free business logic for Miuni Settings.
//!
//! The UI crate depends on this crate; nothing here may import GTK, GDK or
//! libadwaita. That keeps the model unit-testable and lets CI run `cargo miri`
//! on it without linking a display stack.

pub mod diagnostics;
pub mod dictionaries;
pub mod settings;
pub mod value;
