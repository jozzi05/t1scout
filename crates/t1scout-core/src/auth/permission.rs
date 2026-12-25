//! Closed permission list and a set of those permissions (ADR 0005 §1).

use std::fmt;

/// One `resource:action` pair from the fixed list in ADR 0005 §1.
///
/// Variants are declared in the ADR resource-table order. Within a resource the actions are
/// `read`, `list`, `create`, `update`, `delete`, `ack`; `import` uses `run`.
///
/// Adding a variant: update [`Self::ALL`], [`Self::as_str`], `mask`, the declaration-order list in
/// `permission_round_trip_and_declaration_order`, ADR 0005, and rebuild the `role_permissions`
/// `CHECK` in a new migration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    EntriesRead,
    EntriesCreate,
    EntriesUpdate,
    EntriesDelete,
    TreatmentsRead,
    TreatmentsCreate,
    TreatmentsUpdate,
    TreatmentsDelete,
    DevicestatusRead,
    DevicestatusCreate,
    DevicestatusUpdate,
    DevicestatusDelete,
    ProfileRead,
    ProfileCreate,
    ProfileUpdate,
    ProfileDelete,
    FoodRead,
    FoodCreate,
    FoodUpdate,
    FoodDelete,
    ActivityRead,
    ActivityCreate,
    ActivityUpdate,
    ActivityDelete,
    AppSettingsRead,
    AppSettingsList,
    AppSettingsCreate,
    AppSettingsUpdate,
    AppSettingsDelete,
    StatusRead,
    AlarmsAck,
    SiteSettingsRead,
    SiteSettingsUpdate,
    TokensRead,
    TokensCreate,
    TokensUpdate,
    TokensDelete,
    RolesRead,
    RolesCreate,
    RolesUpdate,
    RolesDelete,
    UsersRead,
    UsersCreate,
    UsersUpdate,
    UsersDelete,
    AuditLogRead,
    ImportRun,
}

impl Permission {
    /// Every permission, in declaration order.
    pub const ALL: [Self; 47] = [
        Self::EntriesRead,
        Self::EntriesCreate,
        Self::EntriesUpdate,
        Self::EntriesDelete,
        Self::TreatmentsRead,
        Self::TreatmentsCreate,
        Self::TreatmentsUpdate,
        Self::TreatmentsDelete,
        Self::DevicestatusRead,
        Self::DevicestatusCreate,
        Self::DevicestatusUpdate,
        Self::DevicestatusDelete,
        Self::ProfileRead,
        Self::ProfileCreate,
        Self::ProfileUpdate,
        Self::ProfileDelete,
        Self::FoodRead,
        Self::FoodCreate,
        Self::FoodUpdate,
        Self::FoodDelete,
        Self::ActivityRead,
        Self::ActivityCreate,
        Self::ActivityUpdate,
        Self::ActivityDelete,
        Self::AppSettingsRead,
        Self::AppSettingsList,
        Self::AppSettingsCreate,
        Self::AppSettingsUpdate,
        Self::AppSettingsDelete,
        Self::StatusRead,
        Self::AlarmsAck,
        Self::SiteSettingsRead,
        Self::SiteSettingsUpdate,
        Self::TokensRead,
        Self::TokensCreate,
        Self::TokensUpdate,
        Self::TokensDelete,
        Self::RolesRead,
        Self::RolesCreate,
        Self::RolesUpdate,
        Self::RolesDelete,
        Self::UsersRead,
        Self::UsersCreate,
        Self::UsersUpdate,
        Self::UsersDelete,
        Self::AuditLogRead,
        Self::ImportRun,
    ];

    /// Stable storage form: `resource:action` with the ADR spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EntriesRead => "entries:read",
            Self::EntriesCreate => "entries:create",
            Self::EntriesUpdate => "entries:update",
            Self::EntriesDelete => "entries:delete",
            Self::TreatmentsRead => "treatments:read",
            Self::TreatmentsCreate => "treatments:create",
            Self::TreatmentsUpdate => "treatments:update",
            Self::TreatmentsDelete => "treatments:delete",
            Self::DevicestatusRead => "devicestatus:read",
            Self::DevicestatusCreate => "devicestatus:create",
            Self::DevicestatusUpdate => "devicestatus:update",
            Self::DevicestatusDelete => "devicestatus:delete",
            Self::ProfileRead => "profile:read",
            Self::ProfileCreate => "profile:create",
            Self::ProfileUpdate => "profile:update",
            Self::ProfileDelete => "profile:delete",
            Self::FoodRead => "food:read",
            Self::FoodCreate => "food:create",
            Self::FoodUpdate => "food:update",
            Self::FoodDelete => "food:delete",
            Self::ActivityRead => "activity:read",
            Self::ActivityCreate => "activity:create",
            Self::ActivityUpdate => "activity:update",
            Self::ActivityDelete => "activity:delete",
            Self::AppSettingsRead => "app-settings:read",
            Self::AppSettingsList => "app-settings:list",
            Self::AppSettingsCreate => "app-settings:create",
            Self::AppSettingsUpdate => "app-settings:update",
            Self::AppSettingsDelete => "app-settings:delete",
            Self::StatusRead => "status:read",
            Self::AlarmsAck => "alarms:ack",
            Self::SiteSettingsRead => "site-settings:read",
            Self::SiteSettingsUpdate => "site-settings:update",
            Self::TokensRead => "tokens:read",
            Self::TokensCreate => "tokens:create",
            Self::TokensUpdate => "tokens:update",
            Self::TokensDelete => "tokens:delete",
            Self::RolesRead => "roles:read",
            Self::RolesCreate => "roles:create",
            Self::RolesUpdate => "roles:update",
            Self::RolesDelete => "roles:delete",
            Self::UsersRead => "users:read",
            Self::UsersCreate => "users:create",
            Self::UsersUpdate => "users:update",
            Self::UsersDelete => "users:delete",
            Self::AuditLogRead => "audit-log:read",
            Self::ImportRun => "import:run",
        }
    }

    /// Exact match on [`Self::as_str`]. Unknown text, including near-misses, is `None`.
    pub fn from_stored(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }

    /// Bit for this permission in a [`PermissionSet`]. Index equals the position in [`Self::ALL`].
    const fn mask(self) -> u64 {
        match self {
            Self::EntriesRead => 1 << 0,
            Self::EntriesCreate => 1 << 1,
            Self::EntriesUpdate => 1 << 2,
            Self::EntriesDelete => 1 << 3,
            Self::TreatmentsRead => 1 << 4,
            Self::TreatmentsCreate => 1 << 5,
            Self::TreatmentsUpdate => 1 << 6,
            Self::TreatmentsDelete => 1 << 7,
            Self::DevicestatusRead => 1 << 8,
            Self::DevicestatusCreate => 1 << 9,
            Self::DevicestatusUpdate => 1 << 10,
            Self::DevicestatusDelete => 1 << 11,
            Self::ProfileRead => 1 << 12,
            Self::ProfileCreate => 1 << 13,
            Self::ProfileUpdate => 1 << 14,
            Self::ProfileDelete => 1 << 15,
            Self::FoodRead => 1 << 16,
            Self::FoodCreate => 1 << 17,
            Self::FoodUpdate => 1 << 18,
            Self::FoodDelete => 1 << 19,
            Self::ActivityRead => 1 << 20,
            Self::ActivityCreate => 1 << 21,
            Self::ActivityUpdate => 1 << 22,
            Self::ActivityDelete => 1 << 23,
            Self::AppSettingsRead => 1 << 24,
            Self::AppSettingsList => 1 << 25,
            Self::AppSettingsCreate => 1 << 26,
            Self::AppSettingsUpdate => 1 << 27,
            Self::AppSettingsDelete => 1 << 28,
            Self::StatusRead => 1 << 29,
            Self::AlarmsAck => 1 << 30,
            Self::SiteSettingsRead => 1 << 31,
            Self::SiteSettingsUpdate => 1 << 32,
            Self::TokensRead => 1 << 33,
            Self::TokensCreate => 1 << 34,
            Self::TokensUpdate => 1 << 35,
            Self::TokensDelete => 1 << 36,
            Self::RolesRead => 1 << 37,
            Self::RolesCreate => 1 << 38,
            Self::RolesUpdate => 1 << 39,
            Self::RolesDelete => 1 << 40,
            Self::UsersRead => 1 << 41,
            Self::UsersCreate => 1 << 42,
            Self::UsersUpdate => 1 << 43,
            Self::UsersDelete => 1 << 44,
            Self::AuditLogRead => 1 << 45,
            Self::ImportRun => 1 << 46,
        }
    }
}

/// A set of [`Permission`] values. Bit `i` is `Permission::ALL[i]`; bits 47..63 stay 0.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct PermissionSet(u64);

impl PermissionSet {
    /// The empty set. A token with no roles has this set.
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Whether `p` is in the set. Holding one permission never implies another.
    pub const fn contains(self, p: Permission) -> bool {
        self.0 & p.mask() != 0
    }

    /// This set plus `p`.
    pub const fn with(self, p: Permission) -> Self {
        Self(self.0 | p.mask())
    }

    /// Permissions in either set.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Members in [`Permission::ALL`] order.
    pub fn iter(self) -> impl Iterator<Item = Permission> {
        Permission::ALL
            .into_iter()
            .filter(move |p| self.contains(*p))
    }

    /// Number of permissions in the set.
    pub const fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    /// Whether the set holds no permission.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Nightscout `*` / API-secret grant: every permission except the t1scout-only ones
    /// (`site-settings`, `users`, `audit-log`, `import`). Includes `tokens:*` and `roles:*`
    /// (ADR 0005 §4).
    pub const fn nightscout_admin() -> Self {
        let mut set = Self::empty();
        let mut rest = Permission::ALL.as_slice();
        while let Some((p, tail)) = rest.split_first() {
            if !p.is_t1scout_only() {
                set = set.with(*p);
            }
            rest = tail;
        }
        set
    }
}

impl Permission {
    /// Resources that no Nightscout string grants (ADR 0005 §1).
    pub const fn is_t1scout_only(self) -> bool {
        matches!(
            self,
            Self::SiteSettingsRead
                | Self::SiteSettingsUpdate
                | Self::UsersRead
                | Self::UsersCreate
                | Self::UsersUpdate
                | Self::UsersDelete
                | Self::AuditLogRead
                | Self::ImportRun
        )
    }
}

impl fmt::Debug for PermissionSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set()
            .entries(self.iter().map(Permission::as_str))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::Permission;

    #[test]
    fn mask_bit_equals_position_in_all() {
        for (i, p) in Permission::ALL.into_iter().enumerate() {
            assert_eq!(p.mask(), 1u64 << i);
        }
    }

    #[test]
    fn each_variant_maps_to_its_all_index() {
        for p in Permission::ALL {
            let index = match p {
                Permission::EntriesRead => 0,
                Permission::EntriesCreate => 1,
                Permission::EntriesUpdate => 2,
                Permission::EntriesDelete => 3,
                Permission::TreatmentsRead => 4,
                Permission::TreatmentsCreate => 5,
                Permission::TreatmentsUpdate => 6,
                Permission::TreatmentsDelete => 7,
                Permission::DevicestatusRead => 8,
                Permission::DevicestatusCreate => 9,
                Permission::DevicestatusUpdate => 10,
                Permission::DevicestatusDelete => 11,
                Permission::ProfileRead => 12,
                Permission::ProfileCreate => 13,
                Permission::ProfileUpdate => 14,
                Permission::ProfileDelete => 15,
                Permission::FoodRead => 16,
                Permission::FoodCreate => 17,
                Permission::FoodUpdate => 18,
                Permission::FoodDelete => 19,
                Permission::ActivityRead => 20,
                Permission::ActivityCreate => 21,
                Permission::ActivityUpdate => 22,
                Permission::ActivityDelete => 23,
                Permission::AppSettingsRead => 24,
                Permission::AppSettingsList => 25,
                Permission::AppSettingsCreate => 26,
                Permission::AppSettingsUpdate => 27,
                Permission::AppSettingsDelete => 28,
                Permission::StatusRead => 29,
                Permission::AlarmsAck => 30,
                Permission::SiteSettingsRead => 31,
                Permission::SiteSettingsUpdate => 32,
                Permission::TokensRead => 33,
                Permission::TokensCreate => 34,
                Permission::TokensUpdate => 35,
                Permission::TokensDelete => 36,
                Permission::RolesRead => 37,
                Permission::RolesCreate => 38,
                Permission::RolesUpdate => 39,
                Permission::RolesDelete => 40,
                Permission::UsersRead => 41,
                Permission::UsersCreate => 42,
                Permission::UsersUpdate => 43,
                Permission::UsersDelete => 44,
                Permission::AuditLogRead => 45,
                Permission::ImportRun => 46,
            };
            assert_eq!(Permission::ALL[index], p);
        }
    }
}
