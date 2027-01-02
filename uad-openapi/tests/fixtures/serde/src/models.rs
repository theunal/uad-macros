use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type UserId = Uuid;
pub type Tags = Vec<String>;
pub type UserPage = Page<User>;

/// A user payload used for both request bodies and responses.
#[derive(Serialize, Deserialize)]
pub struct User {
    pub id: UserId,
    #[serde(rename = "displayName")]
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    #[serde(default)]
    pub bio: Option<String>,
    #[serde(skip)]
    pub internal: bool,
    #[serde(skip_serializing)]
    pub password: String,
    #[serde(skip_deserializing)]
    pub computed: u32,
    pub tags: Vec<Tags>,
    pub scores: HashMap<String, i32>,
    pub metrics: BTreeMap<UserId, u32>,
    pub code: [u8; 4],
    pub boxed: Box<String>,
    pub shared: Arc<Vec<i32>>,
    pub rc_shared: Rc<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: NaiveDateTime,
    pub birthday: Option<NaiveDate>,
    pub alarm: NaiveTime,
    pub metadata: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<serde_json::Value>,
    pub balance: Money,
}

#[derive(Serialize, Deserialize)]
pub struct Contact {
    pub email: String,
    pub phone: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub user_id: UserId,
    #[serde(rename = "display")]
    pub name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(flatten)]
    pub contact: Contact,
    pub extra: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strict {
    pub id: u32,
}

#[derive(Serialize, Deserialize)]
pub struct WithMap {
    pub name: String,
    #[serde(flatten)]
    pub rest: HashMap<String, String>,
}

#[derive(Serialize, Deserialize)]
pub struct MaybeContact {
    pub name: String,
    #[serde(flatten)]
    pub contact: Option<Contact>,
}

#[derive(Serialize, Deserialize)]
pub struct Newtype(pub String);

#[derive(Serialize, Deserialize)]
pub struct Pair(pub u32, pub String);

#[derive(Serialize, Deserialize)]
pub struct UnitStruct;

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct WrappedId {
    pub value: UserId,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
pub struct Directional {
    #[serde(rename(serialize = "out", deserialize = "in"))]
    pub value_name: String,
    pub other_field: u32,
}

#[derive(Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct TreeNode {
    pub label: String,
    pub children: Vec<TreeNode>,
    pub parent: Option<Box<TreeNode>>,
}

/// Manual serde implementation described by `[types."crate::models::Money"]`.
pub struct Money {
    pub cents: i64,
    pub currency: String,
}

/// Manual serde implementation described by
/// `[types."crate::models::ProtectedId"]`.
pub struct ProtectedId(pub String);
