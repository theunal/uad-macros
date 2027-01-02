use uad::prelude::*;
use uad::{ApiResult, Json};

use crate::enums::{
    DirectionalEnum, DirectionalFields, Event, Id, Message, Role, Shape, SimpleTagged,
};
use crate::hidden_types::{PlainAttributed, PlainResponse};
use crate::models::{
    Directional, MaybeContact, Newtype, Pair, Profile, ProtectedId, Strict, TreeNode, UnitStruct,
    User, UserPage, WithMap, WrappedId,
};
use crate::payloads::{
    CreateOrder, DirectionalPayload, Health, ItemPath, ListQuery, SessionInfo,
};

#[derive(serde::Serialize)]
pub struct FullMenuResponse {
    pub restaurant_id: ProtectedId,
    pub items: Vec<ItemPath>,
}

#[derive(serde::Serialize)]
pub struct OrderResponse {
    pub order_id: uuid::Uuid,
    pub owner: User,
    pub profile: Profile,
    pub strict: Strict,
    pub with_map: WithMap,
    pub maybe_contact: MaybeContact,
    pub newtype: Newtype,
    pub pair: Pair,
    pub unit: UnitStruct,
    pub wrapped: WrappedId,
    pub directional: Directional,
    pub page: UserPage,
    pub tree: TreeNode,
    pub role: Role,
    pub shape: Shape,
    pub event: Event,
    pub message: Message,
    pub id: Id,
    pub simple: SimpleTagged,
    pub dir_enum: DirectionalEnum,
    pub dir_fields: DirectionalFields,
    pub reexported: crate::api_types::User,
}

/// Plain type without derives or serde attributes.
#[get("/api/v1/plain")]
#[public]
pub async fn plain() -> ApiResult<PlainResponse> {
    todo!()
}

/// Plain type with serde attributes but no derive.
#[get("/api/v1/plain-attributed")]
#[public]
pub async fn plain_attributed() -> ApiResult<PlainAttributed> {
    todo!()
}

/// Directional rename request/response fixture.
#[post("/api/v1/directional")]
#[public]
pub async fn directional(
    #[body] body: DirectionalPayload,
) -> ApiResult<DirectionalPayload> {
    todo!()
}

/// Directional `rename_all_fields` request/response fixture.
#[post("/api/v1/directional-fields")]
#[public]
pub async fn directional_fields(
    #[body] body: DirectionalFields,
) -> ApiResult<DirectionalFields> {
    todo!()
}

/// Profile as both request and response (flatten + rename_all).
#[post("/api/v1/profiles")]
#[public]
pub async fn profile(#[body] body: Profile) -> ApiResult<Profile> {
    todo!()
}

/// Service health check.
///
/// Returns the running version. The handler's documentation becomes the
/// operation summary and description.
#[get("/api/v1/health")]
#[public]
pub async fn health() -> Json<Health> {
    todo!()
}

/// Create an order.
#[post("/api/v1/orders")]
#[authorize(Permission::OrderWrite)]
pub async fn create_order(
    #[body] #[validate] body: CreateOrder,
) -> ApiResult<OrderResponse> {
    todo!()
}

/// Upsert a user.
#[post("/api/v1/users")]
#[public]
pub async fn upsert_user(#[body] #[validate] body: User) -> ApiResult<User> {
    todo!()
}

/// Echo a message.
#[post("/api/v1/messages")]
#[public]
pub async fn echo_message(#[body] body: Message) -> ApiResult<Message> {
    todo!()
}

/// List orders.
#[get("/api/v1/orders")]
#[public]
pub async fn list_orders(#[query] query: ListQuery) -> Json<UserPage> {
    todo!()
}

/// Session info (API-key protected).
#[get("api/v1/session")]
#[authorize]
pub async fn session() -> Result<Json<SessionInfo>, std::convert::Infallible> {
    todo!()
}

/// Tenant-scoped item.
#[get("/api/v1/tenants/{tenant_id}/items/{item_id}")]
#[public]
pub async fn tenant_item(#[path] path: ItemPath) -> ApiResult<Health> {
    todo!()
}

/// Tuple path extractor.
#[get("/keys/{id}/{name}")]
#[public]
pub async fn key(#[path] path: (u32, String)) -> Json<String> {
    todo!()
}

/// Protected menu endpoint.
#[get("/restaurants/{restaurant_id}/menu")]
#[authorize]
pub async fn menu(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<()>>,
    axum::extract::Extension(user): axum::extract::Extension<CurrentUser>,
    #[path] restaurant_id: ProtectedId,
) -> ApiResult<FullMenuResponse> {
    todo!()
}

/// Purge the cache.
#[delete("/cache")]
#[public]
pub async fn purge_cache() {
    todo!()
}

/// Raw text response.
#[get("/ping")]
#[public]
pub async fn ping() -> &'static str {
    "pong"
}

/// Unit response.
#[get("/noop")]
#[public]
pub async fn noop() {}

/// `Result<(), E>` unit success response.
#[delete("/api/v1/empty")]
#[public]
pub async fn empty_result() -> Result<(), std::io::Error> {
    todo!()
}
