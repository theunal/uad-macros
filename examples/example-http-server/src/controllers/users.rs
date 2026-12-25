use uad_macros::*;

// Controller seviyesinde:
// - middleware listesi (logging, rate_limit, cors) her public olmayan rotaya kopyalanır
// - #[authorize(crate::domain::permission::Permission::UserRead)] auth'u da kapsar,
//   ayrıca #[middleware(auth)] gerekmez
#[controller("/api/users")]
#[middleware(logging, rate_limit(120), cors)]
#[authorize(crate::domain::permission::Permission::UserRead)]
pub mod users_controller {
    use std::sync::Arc;

    use axum::extract::{Path, Query, State};
    use axum::{Extension, Json};
    use serde::{Deserialize, Serialize};
    use uad_macros::*;

    use crate::CurrentUser;
    use crate::domain::permission::Permission;
    use crate::domain::user::User;
    use crate::error::{AppError, AppResult};
    use crate::state::AppState;
    use crate::validation_rules::Validator;

    #[derive(Debug, Deserialize)]
    pub struct UserBody {
        pub name: String,
    }

    #[derive(Debug, Deserialize, Serialize)]
    pub struct UserQuery {
        pub filter: Option<String>,
    }

    #[derive(Debug, Serialize)]
    pub struct MeResponse {
        pub username: String,
        pub permissions: Vec<Permission>,
        pub is_admin: bool,
    }

    pub struct UserNameValidator;

    impl Validator<UserBody> for UserNameValidator {
        fn check(&self, value: &UserBody) -> Result<(), String> {
            let name = value.name.trim();
            if name.is_empty() {
                return Err("name boş olamaz".into());
            }
            if name.chars().count() > 32 {
                return Err("name en fazla 32 karakter olabilir".into());
            }
            Ok(())
        }
    }

    pub struct NoBlockedNameValidator;

    impl Validator<UserBody> for NoBlockedNameValidator {
        fn check(&self, value: &UserBody) -> Result<(), String> {
            if value.name.trim().eq_ignore_ascii_case("blocked") {
                Err("bu isim engelli".into())
            } else {
                Ok(())
            }
        }
    }

    pub struct FilterValidator;

    impl Validator<UserQuery> for FilterValidator {
        fn check(&self, value: &UserQuery) -> Result<(), String> {
            if let Some(filter) = &value.filter
                && filter.trim().is_empty()
            {
                return Err("filter boş olamaz".into());
            }
            Ok(())
        }
    }

    // GET /api/users — çıplak route controller öneki; controller izni UserRead yeterli.
    #[get]
    pub async fn list(
        State(state): State<Arc<AppState>>,
        Query(query): Query<UserQuery>,
    ) -> AppResult<Json<Vec<User>>> {
        let filter = query.filter;
        let users = state.users.lock().expect("users lock");
        let filtered: Vec<User> = users
            .iter()
            .filter(|user| match &filter {
                Some(needle) => user.name.contains(needle),
                None => true,
            })
            .cloned()
            .collect();
        AppResult::ok(Json(filtered))
    }

    // POST /api/users — controller UserRead + route UserWrite (AND).
    // Gruplanmış iki validator aynı attribute içinde sırayla çalışır.
    #[post]
    #[authorize(Permission::UserWrite)]
    #[validator((UserNameValidator, body), (NoBlockedNameValidator, body))]
    pub async fn create(
        State(state): State<Arc<AppState>>,
        Extension(current_user): Extension<CurrentUser>,
        Json(body): Json<UserBody>,
    ) -> AppResult<Json<User>> {
        let mut users = state.users.lock().expect("users lock");
        let id = users.iter().map(|user| user.id).max().unwrap_or(0) + 1;
        let user = User {
            id,
            name: body.name.trim().to_owned(),
        };
        users.push(user.clone());
        eprintln!(
            "[audit] {} kullanıcı oluşturdu: {}",
            current_user.username, user.id
        );
        AppResult::ok(Json(user))
    }

    // GET /api/users/{id} — controller izni miras alınır.
    #[get("/{id}")]
    pub async fn show(
        State(state): State<Arc<AppState>>,
        Path(id): Path<u64>,
    ) -> AppResult<Json<User>> {
        let users = state.users.lock().expect("users lock");
        let user = users.iter().find(|user| user.id == id).cloned();
        match user {
            Some(user) => AppResult::ok(Json(user)),
            None => AppError::NotFound(format!("kullanıcı {id} bulunamadı")).into(),
        }
    }

    // PUT /api/users/{id} — üst üste iki #[validator] attribute'u (yukarıdan aşağı).
    #[put("/{id}")]
    #[authorize(Permission::UserWrite)]
    #[validator(UserNameValidator, body)]
    #[validator(NoBlockedNameValidator, body)]
    pub async fn update(
        State(state): State<Arc<AppState>>,
        Path(id): Path<u64>,
        Json(body): Json<UserBody>,
    ) -> AppResult<Json<User>> {
        let mut users = state.users.lock().expect("users lock");
        let Some(user) = users.iter_mut().find(|user| user.id == id) else {
            return AppError::NotFound(format!("kullanıcı {id} bulunamadı")).into();
        };
        user.name = body.name.trim().to_owned();
        AppResult::ok(Json(user.clone()))
    }

    // PATCH /api/users/{id} — ilk kontrol çıplak, sonraki parantezli.
    #[patch("/{id}")]
    #[authorize(Permission::UserWrite)]
    #[validator(UserNameValidator, body, (NoBlockedNameValidator, body))]
    pub async fn patch(
        State(state): State<Arc<AppState>>,
        Path(id): Path<u64>,
        Json(body): Json<UserBody>,
    ) -> AppResult<Json<User>> {
        let mut users = state.users.lock().expect("users lock");
        let Some(user) = users.iter_mut().find(|user| user.id == id) else {
            return AppError::NotFound(format!("kullanıcı {id} bulunamadı")).into();
        };
        user.name = body.name.trim().to_owned();
        AppResult::ok(Json(user.clone()))
    }

    // DELETE /api/users/{id} — controller izni + adlandırılmış "admin_only" politikası (AND).
    #[delete("/{id}")]
    #[authorize("admin_only")]
    pub async fn remove(
        State(state): State<Arc<AppState>>,
        Path(id): Path<u64>,
    ) -> AppResult<Json<User>> {
        let mut users = state.users.lock().expect("users lock");
        let Some(index) = users.iter().position(|user| user.id == id) else {
            return AppError::NotFound(format!("kullanıcı {id} bulunamadı")).into();
        };
        AppResult::ok(Json(users.remove(index)))
    }

    // GET /api/users/me — #[skip_authorize]: controller izni düşer, kimlik doğrulama kalır.
    #[skip_authorize]
    #[get("/me")]
    pub async fn me(Extension(current_user): Extension<CurrentUser>) -> Json<MeResponse> {
        Json(MeResponse {
            username: current_user.username,
            permissions: current_user.permissions,
            is_admin: current_user.is_admin,
        })
    }

    // GET /api/users/health — #[public]: auth, authorize ve controller middleware'i çalışmaz.
    #[public]
    #[get("/health")]
    pub async fn health() -> &'static str {
        "users controller: ok"
    }

    // GET /api/users/search — iki parametreye tek validator.
    #[get("/search")]
    pub async fn search(
        State(state): State<Arc<AppState>>,
        Query(query): Query<UserQuery>,
    ) -> AppResult<Json<Vec<User>>> {
        let filter = query.filter;
        let users = state.users.lock().expect("users lock");
        let filtered: Vec<User> = users
            .iter()
            .filter(|user| match &filter {
                Some(needle) => user.name.contains(needle),
                None => true,
            })
            .cloned()
            .collect();
        AppResult::ok(Json(filtered))
    }

    // GET /api/users/checked — #[validator] Query parametresinde.
    #[get("/checked")]
    #[validator(FilterValidator, query)]
    pub async fn checked(Query(query): Query<UserQuery>) -> AppResult<Json<UserQuery>> {
        AppResult::ok(Json(query))
    }
}
