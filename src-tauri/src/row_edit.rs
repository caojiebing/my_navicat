use std::collections::HashSet;

use serde::Deserialize;

use crate::{
    dataset::{
        ident, invalid, key_predicates, text_equals, write_one, writes_are_transactional, Column,
        Relation,
    },
    driver::Driver,
    metadata,
    model::{Engine, Result},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "mode")]
pub enum RowEdit {
    Insert {
        values: Vec<Value>,
    },
    Update {
        #[serde(rename = "keyColumns")]
        key_columns: Vec<String>,
        key: Vec<String>,
        values: Vec<Value>,
    },
}

#[derive(Deserialize)]
pub struct Value {
    column: String,
    value: Option<String>,
    previous: Option<String>,
}

pub fn editable(column: &Column, engine: Engine) -> bool {
    let kind = column.native_type.as_str();
    if column.generated || column.identity || column.unsupported || column.binary(engine) {
        return false;
    }
    match engine {
        Engine::Mysql => matches!(
            kind,
            "char"
                | "varchar"
                | "tinytext"
                | "text"
                | "mediumtext"
                | "longtext"
                | "enum"
                | "set"
                | "tinyint"
                | "smallint"
                | "mediumint"
                | "int"
                | "bigint"
                | "decimal"
                | "float"
                | "double"
                | "date"
                | "datetime"
                | "timestamp"
                | "time"
                | "year"
                | "json"
        ),
        Engine::Postgres => matches!(
            kind,
            "text"
                | "varchar"
                | "bpchar"
                | "int2"
                | "int4"
                | "int8"
                | "numeric"
                | "float4"
                | "float8"
                | "bool"
                | "date"
                | "time"
                | "timetz"
                | "timestamp"
                | "timestamptz"
                | "uuid"
                | "json"
                | "jsonb"
        ),
        Engine::SqlServer => matches!(
            kind,
            "char"
                | "varchar"
                | "nchar"
                | "nvarchar"
                | "text"
                | "ntext"
                | "tinyint"
                | "smallint"
                | "int"
                | "bigint"
                | "decimal"
                | "numeric"
                | "float"
                | "real"
                | "money"
                | "smallmoney"
                | "bit"
                | "date"
                | "smalldatetime"
                | "datetime"
                | "datetime2"
                | "datetimeoffset"
                | "time"
                | "uniqueidentifier"
                | "xml"
        ),
    }
}

fn value_parameter(engine: Engine, column: &Column, index: usize) -> String {
    match engine {
        Engine::Mysql => "?".into(),
        Engine::Postgres => format!(
            "(${index}::text)::pg_catalog.{}",
            ident(engine, &column.native_type)
        ),
        Engine::SqlServer => format!("@P{index}"),
    }
}

pub async fn save(
    driver: &mut Driver,
    engine: Engine,
    table: &Relation,
    edit: &RowEdit,
) -> Result<()> {
    let columns = metadata::columns(driver, engine, table).await?;
    if !writes_are_transactional(driver, engine, table).await? {
        return Err(invalid("此表不支持事务编辑"));
    }
    let values = match edit {
        RowEdit::Insert { values } | RowEdit::Update { values, .. } => values,
    };
    let mut seen = HashSet::new();
    let fields = values
        .iter()
        .map(|value| {
            if !seen.insert(&value.column) {
                return Err(invalid("同一字段不能重复保存"));
            }
            columns
                .iter()
                .find(|column| column.name == value.column && editable(column, engine))
                .ok_or_else(|| invalid(format!("字段 {} 不可编辑或已变更", value.column)))
        })
        .collect::<Result<Vec<_>>>()?;
    let names = fields
        .iter()
        .map(|column| ident(engine, &column.name))
        .collect::<Vec<_>>();
    let placeholders = fields
        .iter()
        .enumerate()
        .map(|(index, column)| value_parameter(engine, column, index + 1))
        .collect::<Vec<_>>();
    let mut parameters = values
        .iter()
        .map(|value| value.value.as_deref())
        .collect::<Vec<_>>();
    let qualified = table.qualified(engine);
    let query = match edit {
        RowEdit::Insert { .. } if values.is_empty() && engine == Engine::Mysql => {
            format!("INSERT INTO {qualified} () VALUES ()")
        }
        RowEdit::Insert { .. } if values.is_empty() => {
            format!("INSERT INTO {qualified} DEFAULT VALUES")
        }
        RowEdit::Insert { .. } => format!(
            "INSERT INTO {qualified} ({}) VALUES ({})",
            names.join(", "),
            placeholders.join(", ")
        ),
        RowEdit::Update {
            key_columns, key, ..
        } => {
            if values.is_empty() {
                return Err(invalid("没有待保存的字段"));
            }
            let mut predicates =
                key_predicates(engine, &columns, key_columns, key, parameters.len())?;
            parameters.extend(key.iter().map(|value| Some(value.as_str())));
            for ((value, column), name) in values.iter().zip(fields).zip(&names) {
                let condition = match value.previous.as_deref() {
                    Some(previous) => {
                        parameters.push(Some(previous));
                        text_equals(engine, &column.projection(engine, false), parameters.len())
                    }
                    None => format!("{name} IS NULL"),
                };
                predicates.push_str(" AND ");
                predicates.push_str(&condition);
            }
            let assignments = names
                .iter()
                .zip(placeholders)
                .map(|(name, value)| format!("{name} = {value}"))
                .collect::<Vec<_>>()
                .join(", ");
            format!("UPDATE {qualified} SET {assignments} WHERE {predicates}")
        }
    };
    if engine == Engine::Mysql {
        driver.execute_fixed(
            "SET SESSION sql_mode = CONCAT_WS(',', NULLIF(@@sql_mode, ''), 'STRICT_ALL_TABLES')"
        ).await?;
    }
    write_one(driver, engine, &query, &parameters).await
}
