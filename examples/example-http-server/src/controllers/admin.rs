use uad_macros::*;

// Controller seviyesinde iki #[authorize] AND ile birleşir:
// "admin_only" politikası VE Permission::AdminAccess izni.
// Auth'u #[authorize] sağlar; ayrıca #[middleware(auth)] yazılmaz.
#[controller("/api/admin")]
#[middleware(logging, cors)]
#[authorize("admin_only")]
#[authorize(crate::domain::permission::Permission::AdminAccess)]
pub mod admin_controller {
    use axum::Extension;
    use uad_macros::*;

    use crate::CurrentUser;

    // GET /api/admin — iki controller gereksinimi de geçmeli.
    #[get]
    pub async fn dashboard() -> &'static str {
        "admin:dashboard"
    }

    // GET /api/admin/profile — #[skip_authorize]: controller politikası ve izni
    // düşer, yalnızca kimlik doğrulama kalır (çıplak #[authorize] gibi).
    #[get("/profile")]
    #[skip_authorize]
    pub async fn profile(Extension(current_user): Extension<CurrentUser>) -> String {
        format!("admin:profile ({})", current_user.username)
    }

    // GET /api/admin/audit — #[skip_authorize] + kendi izni UserRead.
    #[get("/audit")]
    #[skip_authorize]
    #[authorize(Permission::UserRead)]
    pub async fn audit() -> &'static str {
        "admin:audit"
    }

    // GET /api/admin/status — #[public]: controller kuralları uygulanmaz.
    #[public]
    #[get("/status")]
    pub async fn status() -> &'static str {
        "admin:status (public)"
    }

    // GET /api/admin/qualified — tam nitelikli izin yolu.
    #[get("/qualified")]
    #[skip_authorize]
    #[authorize(crate::domain::permission::Permission::AdminAccess)]
    pub async fn qualified() -> &'static str {
        "admin:qualified"
    }
}
