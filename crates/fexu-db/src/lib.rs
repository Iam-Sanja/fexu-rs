//! Repository contract implemented by the model derive.
//!
//! SQL comes from SeaQuery. PostgreSQL runs through `sqlx-postgres` and
//! `sqlx-core`. SQLite runs through rusqlite on a dedicated thread.

mod database;
mod error;
mod postgres;
mod query;
mod report;
mod rows;
mod sql;
mod sqlite;
mod testing;
mod unit;
mod write;

pub mod driver {
    pub use crate::database::{
        ConnectOptions, ConnectionTrait, Database, DatabaseBackend, DatabaseConnection,
        DatabaseTransaction, DbBackend, ExecResult, PinnedSqlite, QueryResult, SqlitePragmaBuilder,
        Statement, TransactionTrait, TryGetable,
    };
    pub use crate::error::{ConstraintKind, DbErr, RuntimeErr};
    pub use sea_query::{self, Value};
}

pub use query::{
    all_of, any_of, col, group_by_parent, load_by_ids, load_children, load_many_to_many,
    load_one_to_one, not, read_model, Aggregate, AggregateFn, Annotated, Bound, Column, Compare,
    Direction, KeysetPage, ManyToMany, ModelQuery, NamedFilter, Predicate, QueryCounter, QueryPage,
    Related, RelationFilter, RowScan, Select, IN_LIMIT, OFFSET_LIMIT, PAGE_LIMIT,
    SCAN_COLLECT_LIMIT, TEXT_MATCH_LIMIT,
};
pub use report::{
    AverageValue, GroupKey, GroupRow, Having, HavingCompare, Measure, MeasureValue, Report,
};

pub use testing::DisposablePostgres;
pub use unit::conclude;
pub use write::{ColumnUpdate, FilteredDelete, LockResult, RowInsert, WriteResult};

use driver::{DatabaseConnection, DatabaseTransaction, DbErr};
use fexu_core::{FexuError, FexuModel};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
pub use sql::{
    date_buckets, date_buckets_with_relations, delete_record, find_by_column, get_record,
    insert_record, kind_of, list_records, query_admin_page, query_admin_page_with_relations,
    query_labels, query_scoped_ids, render_add_column, render_add_column_referencing,
    render_create_index, render_create_table, render_drop_column, render_drop_index,
    render_drop_table, render_rename_column, render_rename_table, render_schema,
    render_table_bundle, update_record, with_checks, AdminPage, AdminPageRequest, ForeignKeyClause,
    PhysicalColumn, ValuePage,
};

#[derive(Debug, Serialize)]
pub struct ListPage<T> {
    pub data: Vec<T>,
    pub limit: usize,
    pub truncated: bool,
}

/// Three states of a PATCH field.
///
/// `Missing` is produced through `#[serde(default)]` when the key is absent.
/// JSON `null` maps to `Null`; a supplied value maps to `Value`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PatchField<T> {
    #[default]
    Missing,
    Null,
    Value(T),
}

pub fn deserialize_patch_date<'de, D>(
    deserializer: D,
) -> Result<PatchField<chrono::NaiveDate>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    deserialize_patch(deserializer, fexu_core::parse_date)
}

pub fn deserialize_patch_time<'de, D>(
    deserializer: D,
) -> Result<PatchField<chrono::NaiveTime>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    deserialize_patch(deserializer, fexu_core::parse_time)
}

pub fn deserialize_patch_datetime<'de, D>(
    deserializer: D,
) -> Result<PatchField<chrono::DateTime<chrono::Utc>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    deserialize_patch(deserializer, fexu_core::parse_datetime_utc)
}

fn deserialize_patch<'de, D, T>(
    deserializer: D,
    parse: fn(&str) -> Result<T, &'static str>,
) -> Result<PatchField<T>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match Option::<String>::deserialize(deserializer)? {
        None => Ok(PatchField::Null),
        Some(text) if text.is_empty() => Ok(PatchField::Null),
        Some(text) => parse(&text)
            .map(PatchField::Value)
            .map_err(serde::de::Error::custom),
    }
}

impl<'de, T> serde::Deserialize<'de> for PatchField<T>
where
    T: serde::Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let present = Option::<T>::deserialize(deserializer)?;
        Ok(match present {
            Some(value) => Self::Value(value),
            None => Self::Null,
        })
    }
}

/// Result of `DELETE` without reloading the deleted record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteOutcome {
    Deleted,
    Missing,
}

#[async_trait::async_trait]
pub trait ModelRepository: FexuModel + Serialize + DeserializeOwned {
    type Create: DeserializeOwned + Send;
    type Update: DeserializeOwned + Send;

    async fn list(db: &DatabaseConnection) -> Result<ListPage<Self>, FexuError>;
    async fn get(db: &DatabaseConnection, id: uuid::Uuid) -> Result<Option<Self>, FexuError>;
    async fn create(db: &DatabaseConnection, input: Self::Create) -> Result<Self, FexuError>;
    async fn update(
        db: &DatabaseConnection,
        id: uuid::Uuid,
        input: Self::Update,
    ) -> Result<Self, FexuError>;
    async fn delete(db: &DatabaseConnection, id: uuid::Uuid) -> Result<DeleteOutcome, FexuError>;
    async fn list_scoped(
        db: &DatabaseConnection,
        scope: &fexu_core::QueryScope,
    ) -> Result<ListPage<Self>, FexuError>;
    async fn get_scoped(
        db: &DatabaseConnection,
        id: uuid::Uuid,
        scope: &fexu_core::QueryScope,
    ) -> Result<Option<Self>, FexuError>;
    async fn update_scoped(
        db: &DatabaseConnection,
        id: uuid::Uuid,
        input: Self::Update,
        scope: &fexu_core::QueryScope,
    ) -> Result<Self, FexuError>;
    async fn delete_scoped(
        db: &DatabaseConnection,
        id: uuid::Uuid,
        scope: &fexu_core::QueryScope,
    ) -> Result<DeleteOutcome, FexuError>;
    async fn get_tx(
        db: &DatabaseTransaction,
        id: uuid::Uuid,
        scope: &fexu_core::QueryScope,
    ) -> Result<Option<Self>, FexuError>;
    async fn create_tx(db: &DatabaseTransaction, input: Self::Create) -> Result<Self, FexuError>;
    async fn update_tx(
        db: &DatabaseTransaction,
        id: uuid::Uuid,
        input: Self::Update,
        scope: &fexu_core::QueryScope,
    ) -> Result<Self, FexuError>;
    async fn delete_tx(
        db: &DatabaseTransaction,
        id: uuid::Uuid,
        scope: &fexu_core::QueryScope,
    ) -> Result<DeleteOutcome, FexuError>;
}

/// SQLite file in the process working directory. Created on first connect.
pub const DEFAULT_SQLITE_URL: &str = "sqlite://db.sqlite3?mode=rwc";

pub async fn connect(url: &str) -> Result<DatabaseConnection, DbErr> {
    let mut options = driver::ConnectOptions::new(url.to_owned());
    if url.starts_with("sqlite:") {
        // One connection keeps in-memory databases and file locks predictable.
        options.max_connections(1);
        // Writers wait instead of failing immediately when another connection
        // holds the SQLite lock. This is not a row lock. The session sets
        // foreign keys and a 5 second busy timeout itself.
        options.map_sqlx_sqlite_opts(|sqlite| {
            sqlite
                .pragma("foreign_keys", "ON")
                .pragma("busy_timeout", "5000")
        });
    }
    driver::Database::connect(options).await
}

#[cfg(test)]
mod tests {
    use super::PatchField;
    use serde::Deserialize;

    #[derive(Debug, Deserialize)]
    struct Sample {
        #[serde(default)]
        name: PatchField<String>,
        #[serde(default)]
        active: PatchField<bool>,
        #[serde(default)]
        note: PatchField<String>,
    }

    #[test]
    fn patch_field_distinguishes_missing_null_and_value() {
        let missing: Sample = serde_json::from_str("{}").unwrap();
        assert_eq!(missing.name, PatchField::Missing);
        assert_eq!(missing.active, PatchField::Missing);
        assert_eq!(missing.note, PatchField::Missing);

        let nulls: Sample =
            serde_json::from_str(r#"{"name":null,"active":null,"note":null}"#).unwrap();
        assert_eq!(nulls.name, PatchField::Null);
        assert_eq!(nulls.active, PatchField::Null);
        assert_eq!(nulls.note, PatchField::Null);

        let values: Sample =
            serde_json::from_str(r#"{"name":"Laptop","active":false,"note":"desk"}"#).unwrap();
        assert_eq!(values.name, PatchField::Value("Laptop".to_owned()));
        assert_eq!(values.active, PatchField::Value(false));
        assert_eq!(values.note, PatchField::Value("desk".to_owned()));
    }
}
