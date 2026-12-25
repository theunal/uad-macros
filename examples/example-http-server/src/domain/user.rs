use serde::{Deserialize, Serialize};

use crate::auth::HasPermissions;
use crate::domain::permission::Permission;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct User {
    pub id: u64,
    pub name: String,
}

/// Kimliği doğrulanmış kullanıcı: `Authorization::protect` tarafından
/// `Extension<CurrentUser>` olarak handler'a eklenir.
#[derive(Clone, Debug)]
pub struct CurrentUser {
    pub username: String,
    pub permissions: Vec<Permission>,
    pub is_admin: bool,
}

impl HasPermissions<Permission> for CurrentUser {
    fn has(&self, permission: &Permission) -> bool {
        self.permissions.contains(permission)
    }
}
