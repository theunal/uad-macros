use serde::{Deserialize, Serialize};

/// A restaurant identifier serialized as its inner string.
#[derive(Debug, Clone, Deserialize)]
pub struct ProtectedId(pub String);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FullMenuResponse {
    pub restaurant_id: String,
    pub restaurant_name: String,
    pub sections: Vec<MenuSection>,
    pub available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuSection {
    pub title: String,
    pub items: Vec<MenuItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuItem {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub price_cents: u64,
    #[serde(default)]
    pub tags: Vec<String>,
}
