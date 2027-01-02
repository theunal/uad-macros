pub mod controllers;
pub mod enums;
pub mod models;
pub mod payloads;
pub mod routes;

pub use models::UserId;

pub mod api_types {
    pub use crate::models::User;
}

mod hidden_types {
    pub struct PlainResponse {
        pub result_code: u16,
        pub status_text: String,
        pub state: PlainState,
    }

    pub enum PlainState {
        Ready,
        Busy,
    }

    #[serde(rename_all = "camelCase")]
    pub struct PlainAttributed {
        pub item_code: String,
        #[serde(rename = "label")]
        pub display_label: String,
        #[serde(skip)]
        pub hidden: bool,
    }
}
