//! Permission model (ADR 0005): explicit `resource:action` permissions and role templates.
//!
//! [`Permission`] is the closed permission list, [`PermissionSet`] is a set of those permissions,
//! and [`Template`] is a named preset used when creating a role.

mod permission;
mod template;

pub use permission::{Permission, PermissionSet};
pub use template::Template;

#[cfg(test)]
mod tests;
