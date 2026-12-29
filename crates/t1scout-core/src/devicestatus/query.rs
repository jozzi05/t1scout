//! Query surface for `devicestatus`: the delete-only [`Table`] impl and age cleanup.
//!
//! [`DeviceStatusTable`] and [`DeviceStatusColumn`] stay crate-private until the device status
//! search issue. [`delete_older_than`] is the only query this slice runs.

use sqlx::SqlitePool;

use super::DeviceStatusError;
use crate::audit::AuditContext;
use crate::change_feed::ChangeFeed;
#[cfg(test)]
use crate::query::FieldMap;
use crate::query::{
    CmpOp, Column, ColumnDef, Field, Filter, MAX_DELETE_ROWS, NoExt, NoRow, Shape, Table, Value,
    ValueType, delete_by_filter,
};
use crate::time::EpochMillis;

/// Columns a query may filter on. Delete-only until the device status search issue: only
/// `recorded_at` (Nightscout `created_at`) is listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceStatusColumn {
    RecordedAt,
}

impl Column for DeviceStatusColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::RecordedAt => ColumnDef {
                sql: "d.recorded_at",
                ty: ValueType::Instant,
                nullable: false,
                shape: Shape::Plain,
            },
        }
    }
}

/// Core `devicestatus` table. Alias `d` matches [`Table::FROM`]. Delete-only until the device
/// status search issue; [`Table::Row`] is [`NoRow`].
pub(crate) struct DeviceStatusTable;

static COLUMNS: [DeviceStatusColumn; 1] = [DeviceStatusColumn::RecordedAt];

impl Table for DeviceStatusTable {
    const TABLE: &'static str = "devicestatus";
    const FROM: &'static str = "devicestatus d";
    const ID: &'static str = "d.id";
    const DELETED_AT: &'static str = "d.deleted_at";
    const MODIFIED_AT: &'static str = "d.modified_at";
    const COLLECTION: crate::change_feed::Collection = crate::change_feed::Collection::DeviceStatus;

    fn select() -> &'static str {
        "d.id"
    }

    fn columns() -> &'static [Self::Column] {
        &COLUMNS
    }

    type Column = DeviceStatusColumn;
    type Row = NoRow;
}

/// Nightscout `created_at` maps to `recorded_at`. No other search fields in this slice.
#[cfg(test)]
pub(crate) const DEVICESTATUS_FIELDS: FieldMap<DeviceStatusColumn> =
    FieldMap::new(&[("created_at", DeviceStatusColumn::RecordedAt)]);

/// Hard-deletes device status rows whose `recorded_at` is strictly older than `cutoff`.
///
/// The comparison is `<` on `recorded_at`: a row whose `recorded_at` equals `cutoff` stays.
/// The caller turns a retention age ("N days") into `cutoff`. Future-dated rows are never
/// removed by age. Soft-deleted rows older than the cutoff are deleted too. Child rows and
/// the Nightscout companion row cascade. The database file does not shrink (no `VACUUM`);
/// freed pages are reused.
///
/// Deletes in committed chunks of at most [`MAX_DELETE_ROWS`], one audit entry per chunk.
/// Returns the total rows deleted.
pub async fn delete_older_than(
    pool: &SqlitePool,
    feed: ChangeFeed,
    ctx: AuditContext,
    at: EpochMillis,
    cutoff: EpochMillis,
) -> Result<u64, DeviceStatusError> {
    let filter = Filter::Cmp {
        col: Field::Core(DeviceStatusColumn::RecordedAt),
        op: CmpOp::Lt,
        value: Value::Instant(cutoff),
    };
    let deleted =
        delete_by_filter::<NoExt<DeviceStatusTable>>(pool, feed, ctx, at, &filter, MAX_DELETE_ROWS)
            .await?;
    tracing::info!(deleted, "device status cleanup");
    Ok(deleted)
}
