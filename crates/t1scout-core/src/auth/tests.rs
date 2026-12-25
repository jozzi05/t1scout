use super::{Permission, PermissionSet, Template};

#[test]
fn permission_round_trip_and_declaration_order() {
    assert_eq!(Permission::ALL.len(), 47);
    for p in Permission::ALL {
        assert_eq!(Permission::from_stored(p.as_str()), Some(p));
    }
    let stored: Vec<&str> = Permission::ALL
        .into_iter()
        .map(Permission::as_str)
        .collect();
    assert_eq!(
        stored,
        [
            "entries:read",
            "entries:create",
            "entries:update",
            "entries:delete",
            "treatments:read",
            "treatments:create",
            "treatments:update",
            "treatments:delete",
            "devicestatus:read",
            "devicestatus:create",
            "devicestatus:update",
            "devicestatus:delete",
            "profile:read",
            "profile:create",
            "profile:update",
            "profile:delete",
            "food:read",
            "food:create",
            "food:update",
            "food:delete",
            "activity:read",
            "activity:create",
            "activity:update",
            "activity:delete",
            "app-settings:read",
            "app-settings:list",
            "app-settings:create",
            "app-settings:update",
            "app-settings:delete",
            "status:read",
            "alarms:ack",
            "site-settings:read",
            "site-settings:update",
            "tokens:read",
            "tokens:create",
            "tokens:update",
            "tokens:delete",
            "roles:read",
            "roles:create",
            "roles:update",
            "roles:delete",
            "users:read",
            "users:create",
            "users:update",
            "users:delete",
            "audit-log:read",
            "import:run",
        ]
    );
}

#[test]
fn unknown_and_near_miss_permission_strings_are_rejected() {
    assert_eq!(Permission::from_stored(""), None);
    assert_eq!(Permission::from_stored("entries"), None);
    assert_eq!(Permission::from_stored("entries:read "), None);
    assert_eq!(Permission::from_stored("Entries:read"), None);
    assert_eq!(Permission::from_stored("api:entries:read"), None);
    assert_eq!(Permission::from_stored("*:*:read"), None);
    assert_eq!(Permission::from_stored("*"), None);
    assert_eq!(Permission::from_stored("entries:list"), None);
    assert_eq!(Permission::from_stored("status:create"), None);
    assert_eq!(Permission::from_stored("alarms:read"), None);
    assert_eq!(Permission::from_stored("app-settings:ack"), None);
    assert_eq!(Permission::from_stored("entries:read\0"), None);
}

#[test]
fn holding_a_permission_does_not_imply_another() {
    let create_only = PermissionSet::empty().with(Permission::EntriesCreate);
    assert!(!create_only.contains(Permission::EntriesRead));

    let non_read = PermissionSet::empty()
        .with(Permission::EntriesCreate)
        .with(Permission::EntriesUpdate)
        .with(Permission::EntriesDelete)
        .with(Permission::TreatmentsCreate)
        .with(Permission::TreatmentsUpdate)
        .with(Permission::TreatmentsDelete)
        .with(Permission::DevicestatusCreate)
        .with(Permission::DevicestatusUpdate)
        .with(Permission::DevicestatusDelete)
        .with(Permission::ProfileCreate)
        .with(Permission::ProfileUpdate)
        .with(Permission::ProfileDelete)
        .with(Permission::FoodCreate)
        .with(Permission::FoodUpdate)
        .with(Permission::FoodDelete)
        .with(Permission::ActivityCreate)
        .with(Permission::ActivityUpdate)
        .with(Permission::ActivityDelete)
        .with(Permission::AppSettingsList)
        .with(Permission::AppSettingsCreate)
        .with(Permission::AppSettingsUpdate)
        .with(Permission::AppSettingsDelete)
        .with(Permission::AlarmsAck)
        .with(Permission::SiteSettingsUpdate)
        .with(Permission::TokensCreate)
        .with(Permission::TokensUpdate)
        .with(Permission::TokensDelete)
        .with(Permission::RolesCreate)
        .with(Permission::RolesUpdate)
        .with(Permission::RolesDelete)
        .with(Permission::UsersCreate)
        .with(Permission::UsersUpdate)
        .with(Permission::UsersDelete)
        .with(Permission::ImportRun);
    assert!(!non_read.contains(Permission::EntriesRead));
    assert!(!non_read.contains(Permission::TreatmentsRead));
    assert!(!non_read.contains(Permission::DevicestatusRead));
    assert!(!non_read.contains(Permission::ProfileRead));
    assert!(!non_read.contains(Permission::FoodRead));
    assert!(!non_read.contains(Permission::ActivityRead));
    assert!(!non_read.contains(Permission::AppSettingsRead));
    assert!(!non_read.contains(Permission::StatusRead));
    assert!(!non_read.contains(Permission::SiteSettingsRead));
    assert!(!non_read.contains(Permission::TokensRead));
    assert!(!non_read.contains(Permission::RolesRead));
    assert!(!non_read.contains(Permission::UsersRead));
    assert!(!non_read.contains(Permission::AuditLogRead));
}

#[test]
fn template_owner_holds_every_permission() {
    let owner: Vec<Permission> = Template::Owner.permissions().iter().collect();
    assert_eq!(owner.as_slice(), Permission::ALL.as_slice());
    assert_eq!(Template::Owner.permissions().len(), 47);
}

#[test]
fn template_cgm_uploader_holds_exactly_its_permissions() {
    let got: Vec<Permission> = Template::CgmUploader.permissions().iter().collect();
    assert_eq!(
        got,
        [
            Permission::EntriesRead,
            Permission::EntriesCreate,
            Permission::EntriesUpdate,
            Permission::EntriesDelete,
            Permission::TreatmentsRead,
            Permission::TreatmentsCreate,
            Permission::TreatmentsUpdate,
            Permission::TreatmentsDelete,
            Permission::DevicestatusRead,
            Permission::DevicestatusCreate,
            Permission::ProfileRead,
            Permission::StatusRead,
        ]
    );
}

#[test]
fn template_closed_loop_holds_exactly_its_permissions() {
    let got: Vec<Permission> = Template::ClosedLoop.permissions().iter().collect();
    assert_eq!(
        got,
        [
            Permission::EntriesRead,
            Permission::EntriesCreate,
            Permission::EntriesUpdate,
            Permission::EntriesDelete,
            Permission::TreatmentsRead,
            Permission::TreatmentsCreate,
            Permission::TreatmentsUpdate,
            Permission::TreatmentsDelete,
            Permission::DevicestatusRead,
            Permission::DevicestatusCreate,
            Permission::DevicestatusUpdate,
            Permission::DevicestatusDelete,
            Permission::ProfileRead,
            Permission::ProfileCreate,
            Permission::ProfileUpdate,
            Permission::ProfileDelete,
            Permission::FoodRead,
            Permission::FoodCreate,
            Permission::FoodUpdate,
            Permission::FoodDelete,
            Permission::ActivityRead,
            Permission::AppSettingsRead,
            Permission::AppSettingsList,
            Permission::AppSettingsCreate,
            Permission::AppSettingsUpdate,
            Permission::AppSettingsDelete,
            Permission::StatusRead,
            Permission::AlarmsAck,
        ]
    );
}

#[test]
fn template_follower_holds_exactly_its_permissions() {
    let got: Vec<Permission> = Template::Follower.permissions().iter().collect();
    assert_eq!(
        got,
        [
            Permission::EntriesRead,
            Permission::TreatmentsRead,
            Permission::DevicestatusRead,
            Permission::ProfileRead,
            Permission::StatusRead,
        ]
    );
}

#[test]
fn template_caregiver_holds_exactly_its_permissions() {
    let got: Vec<Permission> = Template::Caregiver.permissions().iter().collect();
    assert_eq!(
        got,
        [
            Permission::EntriesRead,
            Permission::TreatmentsRead,
            Permission::TreatmentsCreate,
            Permission::DevicestatusRead,
            Permission::ProfileRead,
            Permission::StatusRead,
            Permission::AlarmsAck,
        ]
    );
}

#[test]
fn template_watch_holds_exactly_its_permissions() {
    let got: Vec<Permission> = Template::Watch.permissions().iter().collect();
    assert_eq!(got, [Permission::EntriesRead, Permission::StatusRead]);
}

#[test]
fn template_reports_viewer_holds_exactly_its_permissions() {
    let got: Vec<Permission> = Template::ReportsViewer.permissions().iter().collect();
    assert_eq!(
        got,
        [
            Permission::EntriesRead,
            Permission::TreatmentsRead,
            Permission::DevicestatusRead,
            Permission::ProfileRead,
            Permission::ActivityRead,
            Permission::StatusRead,
        ]
    );
}

#[test]
fn permission_set_union_and_empty() {
    let empty = PermissionSet::empty();
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    for p in Permission::ALL {
        assert!(!empty.contains(p));
    }

    let union = PermissionSet::empty()
        .with(Permission::EntriesRead)
        .union(PermissionSet::empty().with(Permission::TreatmentsRead));
    let got: Vec<Permission> = union.iter().collect();
    assert_eq!(got, [Permission::EntriesRead, Permission::TreatmentsRead]);
}

#[test]
fn permission_set_iter_follows_all_order_and_len_matches_count() {
    let mixed = PermissionSet::empty()
        .with(Permission::StatusRead)
        .with(Permission::EntriesRead)
        .with(Permission::ImportRun);
    let got: Vec<Permission> = mixed.iter().collect();
    assert_eq!(
        got,
        [
            Permission::EntriesRead,
            Permission::StatusRead,
            Permission::ImportRun,
        ]
    );

    assert_eq!(
        Template::Owner.permissions().len(),
        Template::Owner.permissions().iter().count()
    );
    assert_eq!(
        Template::CgmUploader.permissions().len(),
        Template::CgmUploader.permissions().iter().count()
    );
    assert_eq!(
        Template::ClosedLoop.permissions().len(),
        Template::ClosedLoop.permissions().iter().count()
    );
    assert_eq!(
        Template::Follower.permissions().len(),
        Template::Follower.permissions().iter().count()
    );
    assert_eq!(
        Template::Caregiver.permissions().len(),
        Template::Caregiver.permissions().iter().count()
    );
    assert_eq!(
        Template::Watch.permissions().len(),
        Template::Watch.permissions().iter().count()
    );
    assert_eq!(
        Template::ReportsViewer.permissions().len(),
        Template::ReportsViewer.permissions().iter().count()
    );
}

#[test]
fn nightscout_admin_is_all_minus_t1scout_only() {
    let admin = PermissionSet::nightscout_admin();
    for p in Permission::ALL {
        assert_eq!(admin.contains(p), !p.is_t1scout_only(), "{}", p.as_str());
    }
    assert!(admin.contains(Permission::TokensDelete));
    assert!(admin.contains(Permission::RolesUpdate));
    assert!(!admin.contains(Permission::SiteSettingsRead));
    assert!(!admin.contains(Permission::UsersCreate));
    assert!(!admin.contains(Permission::AuditLogRead));
    assert!(!admin.contains(Permission::ImportRun));
}

#[test]
fn permission_set_debug_lists_permission_strings() {
    let set = PermissionSet::empty()
        .with(Permission::EntriesRead)
        .with(Permission::AlarmsAck);
    let debug = format!("{set:?}");
    assert_eq!(debug, r#"{"entries:read", "alarms:ack"}"#);
    assert_eq!(format!("{:?}", PermissionSet::empty()), "{}");
}

#[test]
fn template_all_lists_the_seven_templates_in_adr_order() {
    assert_eq!(
        Template::ALL,
        [
            Template::Owner,
            Template::CgmUploader,
            Template::ClosedLoop,
            Template::Follower,
            Template::Caregiver,
            Template::Watch,
            Template::ReportsViewer,
        ]
    );
}
