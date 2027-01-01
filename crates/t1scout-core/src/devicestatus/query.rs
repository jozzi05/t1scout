//! Query surface for `devicestatus`: filterable columns, the [`Table`] impl and age cleanup.
//!
//! Child-table fields are fixed correlated predicates on the child primary key (ADR 0006 §4): a value column is a
//! scalar subquery, a presence column an `EXISTS`. A document without that child reads as NULL / not present, so a
//! negated condition (`$ne`, `$nin`, `$exists: false`) also matches it, as in MongoDB. Nightscout field names stay
//! out of this module.

use sqlx::SqlitePool;

use super::DeviceStatusError;
use crate::audit::AuditContext;
use crate::change_feed::ChangeFeed;
use crate::id::CoreId;
use crate::query::{
    CmpOp, Column, ColumnDef, Field, Filter, MAX_DELETE_ROWS, NoExt, Shape, Table, Value,
    ValueType, delete_by_filter,
};
use crate::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

/// Columns a query may filter or sort on. `id` is the table primary key ([`Table::ID`]); the engine appends it to
/// every sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceStatusColumn {
    RecordedAt,
    Device,
    /// Fixed expression: true while the row is not soft-deleted.
    IsLive,
    /// An `uploader` child row exists.
    Uploader,
    UploaderBattery,
    /// A `pump` child row exists.
    Pump,
    PumpReservoir,
    PumpBatteryPercent,
    /// A `loop` child row exists.
    Loop,
    /// A `loop` child row with `enacted = 1` exists.
    LoopEnacted,
    LoopFailureReason,
    LoopIob,
    LoopCob,
    /// An `openaps` child row exists.
    Openaps,
    OpenapsIob,
}

const fn plain(sql: &'static str, ty: ValueType, nullable: bool) -> ColumnDef {
    ColumnDef {
        sql,
        ty,
        nullable,
        shape: Shape::Plain,
    }
}

const fn presence(sql: &'static str) -> ColumnDef {
    ColumnDef {
        sql,
        ty: ValueType::Bool,
        nullable: false,
        shape: Shape::Presence,
    }
}

impl Column for DeviceStatusColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::RecordedAt => plain("d.recorded_at", ValueType::Instant, false),
            Self::Device => plain("d.device", ValueType::Text, true),
            Self::IsLive => plain("(d.deleted_at IS NULL)", ValueType::Bool, false),
            Self::Uploader => {
                presence("EXISTS (SELECT 1 FROM devicestatus_uploader c WHERE c.parent_id = d.id)")
            }
            Self::UploaderBattery => plain(
                "(SELECT c.battery FROM devicestatus_uploader c WHERE c.parent_id = d.id)",
                ValueType::Integer,
                true,
            ),
            Self::Pump => {
                presence("EXISTS (SELECT 1 FROM devicestatus_pump c WHERE c.parent_id = d.id)")
            }
            Self::PumpReservoir => plain(
                "(SELECT c.reservoir FROM devicestatus_pump c WHERE c.parent_id = d.id)",
                ValueType::Real,
                true,
            ),
            Self::PumpBatteryPercent => plain(
                "(SELECT c.battery_percent FROM devicestatus_pump c WHERE c.parent_id = d.id)",
                ValueType::Integer,
                true,
            ),
            Self::Loop => {
                presence("EXISTS (SELECT 1 FROM devicestatus_loop c WHERE c.parent_id = d.id)")
            }
            Self::LoopEnacted => presence(
                "EXISTS (SELECT 1 FROM devicestatus_loop c WHERE c.parent_id = d.id AND c.enacted = 1)",
            ),
            Self::LoopFailureReason => plain(
                "(SELECT c.failure_reason FROM devicestatus_loop c WHERE c.parent_id = d.id)",
                ValueType::Text,
                true,
            ),
            Self::LoopIob => plain(
                "(SELECT c.iob FROM devicestatus_loop c WHERE c.parent_id = d.id)",
                ValueType::Real,
                true,
            ),
            Self::LoopCob => plain(
                "(SELECT c.cob FROM devicestatus_loop c WHERE c.parent_id = d.id)",
                ValueType::Real,
                true,
            ),
            Self::Openaps => {
                presence("EXISTS (SELECT 1 FROM devicestatus_openaps c WHERE c.parent_id = d.id)")
            }
            Self::OpenapsIob => plain(
                "(SELECT c.iob FROM devicestatus_openaps c WHERE c.parent_id = d.id)",
                ValueType::Real,
                true,
            ),
        }
    }
}

/// Parent columns of one search hit. Child values are not loaded: a reader renders the stored document.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct DeviceStatusHead {
    pub id: CoreId,
    pub modified_at: Option<EpochMillis>,
    pub server_created_at: Option<EpochMillis>,
    pub deleted_at: Option<EpochMillis>,
    pub recorded_at: DocInstant,
    #[sqlx(rename = "utc_offset_min")]
    pub utc_offset: Option<UtcOffsetMinutes>,
}

/// Core `devicestatus` table. Alias `d` matches [`Table::FROM`].
pub struct DeviceStatusTable;

static COLUMNS: [DeviceStatusColumn; 15] = [
    DeviceStatusColumn::RecordedAt,
    DeviceStatusColumn::Device,
    DeviceStatusColumn::IsLive,
    DeviceStatusColumn::Uploader,
    DeviceStatusColumn::UploaderBattery,
    DeviceStatusColumn::Pump,
    DeviceStatusColumn::PumpReservoir,
    DeviceStatusColumn::PumpBatteryPercent,
    DeviceStatusColumn::Loop,
    DeviceStatusColumn::LoopEnacted,
    DeviceStatusColumn::LoopFailureReason,
    DeviceStatusColumn::LoopIob,
    DeviceStatusColumn::LoopCob,
    DeviceStatusColumn::Openaps,
    DeviceStatusColumn::OpenapsIob,
];

impl Table for DeviceStatusTable {
    const TABLE: &'static str = "devicestatus";
    const FROM: &'static str = "devicestatus d";
    const ID: &'static str = "d.id";
    const DELETED_AT: &'static str = "d.deleted_at";
    const MODIFIED_AT: &'static str = "d.modified_at";
    const COLLECTION: crate::change_feed::Collection = crate::change_feed::Collection::DeviceStatus;

    fn select() -> &'static str {
        "d.id, d.modified_at, d.server_created_at, d.deleted_at, d.recorded_at, d.utc_offset_min"
    }

    fn columns() -> &'static [Self::Column] {
        &COLUMNS
    }

    type Column = DeviceStatusColumn;
    type Row = DeviceStatusHead;
}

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
