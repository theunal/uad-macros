use uad_macros::*;

// Öneksiz controller: çıplak `#[get]` kök yola (`/`) eşlenir.
#[controller]
pub mod root_controller {
    use uad_macros::*;

    #[get]
    #[public]
    pub async fn index() -> &'static str {
        "uad-macros example server: /ping, /head-check, /echo, /secure/*, /api/users, /api/admin, /api/catalog, /api/reports"
    }
}
