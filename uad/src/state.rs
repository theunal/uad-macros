//! Default application state.
//!
//! Applications may use this type directly (`crate::state::AppState` can be a
//! one-line re-export) or define their own `crate::state::AppState`; the macros
//! refer to the application-owned path `crate::state::AppState`.

/// Extensible default state. Add application services by wrapping it in your
/// own `crate::state::AppState` or by moving shared handles into extensions.
#[derive(Clone, Debug, Default)]
pub struct AppState {
    _private: (),
}

impl AppState {
    pub fn new() -> Self {
        Self::default()
    }
}
