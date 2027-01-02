use serde::{Deserialize, Serialize};
use uad::Validate;

use crate::enums::DirectionalEnum;
use crate::models::Directional;

#[derive(Serialize, Deserialize)]
pub struct DirectionalPayload {
    pub directional: Directional,
    pub dir_enum: DirectionalEnum,
}

#[derive(Serialize, Deserialize, Validate)]
pub struct CreateOrder {
    #[validate(required, max_length = 40)]
    pub customer: String,
    #[validate(max_length = 5)]
    pub items: Vec<String>,
    #[serde(default)]
    #[validate(range(min = -10, max = 100))]
    pub discount: i32,
    #[validate(range(min = 1))]
    pub quantity: u32,
    #[validate(range(max = 9999))]
    pub price_cents: u64,
    #[validate(required)]
    pub note: Option<String>,
    #[serde(default)]
    pub coupon: Option<String>,
    #[serde(rename = "orderNotes")]
    pub notes: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Filters {
    #[serde(default)]
    pub min_price: Option<u32>,
    #[serde(default)]
    pub max_price: Option<u32>,
}

#[derive(Serialize, Deserialize, Validate)]
pub struct ListQuery {
    #[serde(default)]
    #[validate(range(min = 1, max = 100))]
    pub limit: u32,
    pub cursor: Option<String>,
    #[serde(default)]
    #[validate(max_length = 50)]
    pub q: String,
    #[serde(rename = "includeArchived")]
    pub include_archived: bool,
    #[serde(flatten)]
    pub filters: Filters,
}

#[derive(Serialize, Deserialize)]
pub struct ItemPath {
    pub tenant_id: uuid::Uuid,
    pub item_id: u32,
}

#[derive(Serialize, Deserialize)]
pub struct Health {
    pub status: String,
    pub version: String,
}

#[derive(Serialize, Deserialize)]
pub struct SessionInfo {
    pub subject: String,
}
