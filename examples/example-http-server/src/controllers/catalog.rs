use uad_macros::*;

// Dış controller: /api öneki, middleware(auth_middleware, logging, rate_limit, cors)
// ve controller izni UserRead. İç modüller ve iç controller'lar bunları miras alır.
#[controller("/api")]
#[middleware(auth_middleware, logging, rate_limit(200), cors)]
#[authorize(crate::domain::permission::Permission::UserRead)]
pub mod api_controller {
    use uad_macros::*;

    // Düz iç modül: önek /api/catalog olur, middleware ve izin miras alınır.
    pub mod catalog {
        use axum::extract::Path;
        use uad_macros::*;

        // GET /api/catalog
        #[get]
        pub async fn list() -> &'static str {
            "catalog:list"
        }

        // GET /api/catalog/{id}
        #[get("/{id}")]
        pub async fn show(Path(id): Path<u64>) -> String {
            format!("catalog:show:{id}")
        }

        // GET /api/catalog/{id}/history — #[skip_authorize]: kimlik doğrulama kalır,
        // UserRead izni düşer.
        #[get("/{id}/history")]
        #[skip_authorize]
        pub async fn history(Path(id): Path<u64>) -> String {
            format!("catalog:history:{id}")
        }

        // Düz modül içinde iç içe #[controller]: önek /api/catalog/featured olur.
        #[controller("/featured")]
        pub mod featured {
            use axum::extract::Path;
            use uad_macros::*;

            // GET /api/catalog/featured
            #[get]
            pub async fn list() -> &'static str {
                "catalog:featured:list"
            }

            // GET /api/catalog/featured/{id} — UserRead + UserWrite (AND).
            #[get("/{id}")]
            #[authorize(Permission::UserWrite)]
            pub async fn show(Path(id): Path<u64>) -> String {
                format!("catalog:featured:show:{id}")
            }
        }
    }

    // İç içe #[controller]: dış controller'ın middleware/authorize'ını miras alır,
    // kendi middleware listesini onların arkasına ekler (yinelenenler tekilleşir).
    #[controller("/reports")]
    #[middleware(cors, rate_limit(10))]
    pub mod reports {
        use uad_macros::*;

        // GET /api/reports
        #[get]
        pub async fn list() -> &'static str {
            "reports:list"
        }

        // POST /api/reports/export — adlandırılmış politika "any_listed_permission":
        // verilen izinlerden en az biri (ctx.permissions) yeterli.
        #[post("/export")]
        #[authorize(
            "any_listed_permission",
            Permission::UserWrite,
            Permission::AdminAccess
        )]
        pub async fn export() -> &'static str {
            "reports:export"
        }

        // GET /api/reports/summary — controller UserRead izni düşer, auth kalır.
        #[get("/summary")]
        #[skip_authorize]
        pub async fn summary() -> &'static str {
            "reports:summary"
        }

        // GET /api/reports/open — herkese açık.
        #[public]
        #[get("/open")]
        pub async fn open() -> &'static str {
            "reports:open"
        }
    }
}
