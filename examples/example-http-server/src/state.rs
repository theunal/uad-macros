use std::sync::Mutex;

use crate::domain::user::User;

/// `MethodRouter<Arc<AppState>>` bu tipe bağlıdır; macro
/// `crate::state::AppState` yolunu üretir.
pub struct AppState {
    pub users: Mutex<Vec<User>>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            users: Mutex::new(vec![
                User {
                    id: 1,
                    name: "ada".into(),
                },
                User {
                    id: 2,
                    name: "bob".into(),
                },
            ]),
        }
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}
