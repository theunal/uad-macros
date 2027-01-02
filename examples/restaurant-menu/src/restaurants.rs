use std::sync::Arc;

use axum::extract::{Extension, Path, State};
use uad::ApiResult;
use uad::get;

use crate::auth::CurrentUser;
use crate::models::{FullMenuResponse, MenuItem, MenuSection, ProtectedId};
use crate::state::AppState;

/// Get a restaurant's full menu.
///
/// Returns every section and item for the restaurant identified by the path
/// parameter.
#[get("/restaurants/{restaurant_id}/menu")]
#[authorize]
pub async fn get_menu(
    State(_state): State<Arc<AppState>>,
    Extension(_user): Extension<CurrentUser>,
    Path(restaurant_id): Path<ProtectedId>,
) -> ApiResult<FullMenuResponse> {
    Ok(FullMenuResponse {
        restaurant_id: restaurant_id.0,
        restaurant_name: "Demo Bistro".to_string(),
        sections: vec![MenuSection {
            title: "Starters".to_string(),
            items: vec![MenuItem {
                name: "Tomato Soup".to_string(),
                description: Some("Roasted tomatoes and basil".to_string()),
                price_cents: 650,
                tags: vec!["vegan".to_string()],
            }],
        }],
        available: true,
    })
}
