use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::models::UserId;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Admin,
    ReadOnly,
    #[serde(rename = "guest-user")]
    Guest,
    #[serde(skip)]
    Internal,
}

#[derive(Serialize, Deserialize)]
pub enum Shape {
    Circle { radius: f64 },
    Point(i32, i32),
    Label(String),
    Empty,
    #[serde(rename = "poly")]
    Polygon(Vec<[f64; 2]>),
}

#[derive(Serialize, Deserialize)]
pub struct UserEdit {
    pub new_name: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Event {
    Created {
        actor_id: UserId,
        at: DateTime<Utc>,
    },
    Deleted,
    #[serde(rename = "renamed")]
    Renamed(UserEdit),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "camelCase")]
pub enum Message {
    Text(String),
    Image { url: String, width: u32 },
    Ping,
    #[serde(skip_serializing)]
    Secret(String),
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Id {
    Numeric(u64),
    Text(String),
    Nothing,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum SimpleTagged {
    #[serde(rename = "one")]
    One,
    #[serde(skip)]
    Hidden { value: String },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum DirectionalEnum {
    #[serde(rename(serialize = "server", deserialize = "client"))]
    Side { name: String },
    Done,
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields(serialize = "camelCase", deserialize = "snake_case")
)]
pub enum DirectionalFields {
    Changed {
        field_name: String,
        other_field: u32,
    },
    Removed,
}
