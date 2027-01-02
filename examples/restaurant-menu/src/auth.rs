use uad::auth::HasPermissions;

use crate::domain::permission::Permission;

#[derive(Clone, Debug)]
pub struct CurrentUser {
    pub id: String,
    pub permissions: Vec<Permission>,
}

impl HasPermissions<Permission> for CurrentUser {
    fn has(&self, permission: &Permission) -> bool {
        self.permissions.contains(permission)
    }
}
