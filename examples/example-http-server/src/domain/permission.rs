use serde::Serialize;

/// `#[authorize(Permission::Variant)]` bu enum'a çözülür.
/// Macro yalnızca `Permission::Variant` ve
/// `crate::domain::permission::Permission::Variant` yollarını kabul eder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Permission {
    UserRead,
    UserWrite,
    AdminAccess,
}
