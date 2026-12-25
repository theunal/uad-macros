// Controller dışındaki bağımsız rotalar: her route macro'su ve authorize /
// middleware / validator biçimi burada ayrıca gösterilir.

use axum::extract::Query;
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use uad_macros::*;

use crate::CurrentUser;
use crate::error::AppResult;
use crate::validation_rules::Validator;

#[get("/ping")]
#[public]
pub async fn ping() -> &'static str {
    "pong"
}

// Aynı yol, farklı method: GET /ping ile birleşir.
#[options("/ping")]
#[public]
pub async fn ping_options() -> &'static str {
    "GET, OPTIONS"
}

#[head("/head-check")]
#[public]
pub async fn head_check() -> &'static str {
    "ok"
}

// Çıplak #[authorize]: kimlik doğrulama yeterli, politika çalışmaz.
#[get("/secure/ping")]
#[authorize]
pub async fn secure_ping(Extension(current_user): Extension<CurrentUser>) -> String {
    format!("secure:ping ({})", current_user.username)
}

// İki #[authorize] attribute'u AND ile birleşir: admin_only VE UserRead.
// İkisi de route macro'sunun üstünde/altında yazılabilir.
#[authorize("admin_only")]
#[get("/secure/and")]
#[authorize(Permission::UserRead)]
pub async fn secure_and() -> &'static str {
    "secure:and"
}

// Tam nitelikli izin yolları; kısa yazımla aynı varyant tekilleşir.
#[get("/secure/qualified")]
#[authorize(
    crate::domain::permission::Permission::UserRead,
    Permission::UserRead,
    crate::domain::permission::Permission::UserWrite
)]
pub async fn secure_qualified() -> &'static str {
    "secure:qualified"
}

// Adlandırılmış "my_policy" + izin listesi. Adlandırılmış politika varsayılan
// politikanın yerine geçer; izinleri kendi closure'ında ctx.permissions ile
// kontrol eder. Bu politikanın kendi 403 yanıtı vardır.
#[get("/secure/policy")]
#[authorize("my_policy", Permission::UserRead)]
pub async fn secure_policy() -> &'static str {
    "secure:policy"
}

// Tek başına #[middleware(auth)]: politika çalışmaz, yalnızca auth.
#[get("/legacy")]
#[middleware(auth)]
pub async fn legacy(Extension(current_user): Extension<CurrentUser>) -> String {
    format!("legacy ({})", current_user.username)
}

// #[middleware] route macro'sunun ÜSTÜNDE: relocate edilir.
// Parametreli rate_limit(N) ve yinelenen cors tekilleşir.
#[middleware(logging, rate_limit(30), cors)]
#[get("/public/above")]
#[authorize]
pub async fn middleware_above() -> &'static str {
    "middleware:above"
}

// Tek attribute içinde yinelenen middleware ilk sırayı korur.
#[get("/dedupe")]
#[middleware(cors, logging, cors)]
#[authorize]
pub async fn middleware_dedupe() -> &'static str {
    "middleware:dedupe"
}

#[derive(Debug, Deserialize)]
pub struct EchoBody {
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct EchoQuery {
    pub tag: String,
}

#[derive(Debug, Serialize)]
pub struct EchoResponse {
    pub name: String,
    pub tag: String,
}

/// Tek validator iki farklı parametre tipinde: `body` ve `query`.
pub struct EchoValidator;

impl Validator<EchoBody> for EchoValidator {
    fn check(&self, value: &EchoBody) -> Result<(), String> {
        if value.name.trim().is_empty() {
            Err("name boş olamaz".into())
        } else {
            Ok(())
        }
    }
}

impl Validator<EchoQuery> for EchoValidator {
    fn check(&self, value: &EchoQuery) -> Result<(), String> {
        if value.tag.trim().is_empty() {
            Err("tag boş olamaz".into())
        } else {
            Ok(())
        }
    }
}

// POST /echo?tag=... — #[validator(V, a, b)]: tek validator, iki parametre.
#[post("/echo")]
#[public]
#[validator(EchoValidator, body, query)]
pub async fn echo(
    Query(query): Query<EchoQuery>,
    Json(body): Json<EchoBody>,
) -> AppResult<Json<EchoResponse>> {
    AppResult::ok(Json(EchoResponse {
        name: body.name.trim().to_owned(),
        tag: query.tag.trim().to_owned(),
    }))
}
