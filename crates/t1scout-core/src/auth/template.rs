//! Role templates (ADR 0005 §3): compiled-in presets, never assigned implicitly.

use super::permission::{Permission, PermissionSet};

/// A named preset for creating a role. Changing a template later does not rewrite roles made from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    Owner,
    CgmUploader,
    ClosedLoop,
    Follower,
    Caregiver,
    Watch,
    ReportsViewer,
}

impl Template {
    /// Every template, in ADR 0005 §3 table order.
    pub const ALL: [Self; 7] = [
        Self::Owner,
        Self::CgmUploader,
        Self::ClosedLoop,
        Self::Follower,
        Self::Caregiver,
        Self::Watch,
        Self::ReportsViewer,
    ];

    /// The permissions this template grants. The caller stores a copy on the role.
    pub const fn permissions(self) -> PermissionSet {
        match self {
            Self::Owner => PermissionSet::empty()
                .with(Permission::EntriesRead)
                .with(Permission::EntriesCreate)
                .with(Permission::EntriesUpdate)
                .with(Permission::EntriesDelete)
                .with(Permission::TreatmentsRead)
                .with(Permission::TreatmentsCreate)
                .with(Permission::TreatmentsUpdate)
                .with(Permission::TreatmentsDelete)
                .with(Permission::DevicestatusRead)
                .with(Permission::DevicestatusCreate)
                .with(Permission::DevicestatusUpdate)
                .with(Permission::DevicestatusDelete)
                .with(Permission::ProfileRead)
                .with(Permission::ProfileCreate)
                .with(Permission::ProfileUpdate)
                .with(Permission::ProfileDelete)
                .with(Permission::FoodRead)
                .with(Permission::FoodCreate)
                .with(Permission::FoodUpdate)
                .with(Permission::FoodDelete)
                .with(Permission::ActivityRead)
                .with(Permission::ActivityCreate)
                .with(Permission::ActivityUpdate)
                .with(Permission::ActivityDelete)
                .with(Permission::AppSettingsRead)
                .with(Permission::AppSettingsList)
                .with(Permission::AppSettingsCreate)
                .with(Permission::AppSettingsUpdate)
                .with(Permission::AppSettingsDelete)
                .with(Permission::StatusRead)
                .with(Permission::AlarmsAck)
                .with(Permission::SiteSettingsRead)
                .with(Permission::SiteSettingsUpdate)
                .with(Permission::TokensRead)
                .with(Permission::TokensCreate)
                .with(Permission::TokensUpdate)
                .with(Permission::TokensDelete)
                .with(Permission::RolesRead)
                .with(Permission::RolesCreate)
                .with(Permission::RolesUpdate)
                .with(Permission::RolesDelete)
                .with(Permission::UsersRead)
                .with(Permission::UsersCreate)
                .with(Permission::UsersUpdate)
                .with(Permission::UsersDelete)
                .with(Permission::AuditLogRead)
                .with(Permission::ImportRun),
            Self::CgmUploader => PermissionSet::empty()
                .with(Permission::EntriesRead)
                .with(Permission::EntriesCreate)
                .with(Permission::EntriesUpdate)
                .with(Permission::EntriesDelete)
                .with(Permission::TreatmentsRead)
                .with(Permission::TreatmentsCreate)
                .with(Permission::TreatmentsUpdate)
                .with(Permission::TreatmentsDelete)
                .with(Permission::DevicestatusRead)
                .with(Permission::DevicestatusCreate)
                .with(Permission::ProfileRead)
                .with(Permission::StatusRead),
            Self::ClosedLoop => PermissionSet::empty()
                .with(Permission::EntriesRead)
                .with(Permission::EntriesCreate)
                .with(Permission::EntriesUpdate)
                .with(Permission::EntriesDelete)
                .with(Permission::TreatmentsRead)
                .with(Permission::TreatmentsCreate)
                .with(Permission::TreatmentsUpdate)
                .with(Permission::TreatmentsDelete)
                .with(Permission::DevicestatusRead)
                .with(Permission::DevicestatusCreate)
                .with(Permission::DevicestatusUpdate)
                .with(Permission::DevicestatusDelete)
                .with(Permission::ProfileRead)
                .with(Permission::ProfileCreate)
                .with(Permission::ProfileUpdate)
                .with(Permission::ProfileDelete)
                .with(Permission::FoodRead)
                .with(Permission::FoodCreate)
                .with(Permission::FoodUpdate)
                .with(Permission::FoodDelete)
                .with(Permission::ActivityRead)
                .with(Permission::AppSettingsRead)
                .with(Permission::AppSettingsList)
                .with(Permission::AppSettingsCreate)
                .with(Permission::AppSettingsUpdate)
                .with(Permission::AppSettingsDelete)
                .with(Permission::StatusRead)
                .with(Permission::AlarmsAck),
            Self::Follower => PermissionSet::empty()
                .with(Permission::EntriesRead)
                .with(Permission::TreatmentsRead)
                .with(Permission::DevicestatusRead)
                .with(Permission::ProfileRead)
                .with(Permission::StatusRead),
            Self::Caregiver => PermissionSet::empty()
                .with(Permission::EntriesRead)
                .with(Permission::TreatmentsRead)
                .with(Permission::TreatmentsCreate)
                .with(Permission::DevicestatusRead)
                .with(Permission::ProfileRead)
                .with(Permission::StatusRead)
                .with(Permission::AlarmsAck),
            Self::Watch => PermissionSet::empty()
                .with(Permission::EntriesRead)
                .with(Permission::StatusRead),
            Self::ReportsViewer => PermissionSet::empty()
                .with(Permission::EntriesRead)
                .with(Permission::TreatmentsRead)
                .with(Permission::DevicestatusRead)
                .with(Permission::ProfileRead)
                .with(Permission::ActivityRead)
                .with(Permission::StatusRead),
        }
    }
}
