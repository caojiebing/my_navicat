use std::{
    fmt::Write as _,
    io::{BufWriter, Write},
    path::Path,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use sqlx::{Executor, Row};

use crate::{
    dataset::{
        self, database_error, ident, invalid, required, validate_name, Column, GridOptions,
        Relation, TextRow,
    },
    driver::{sqlx_error, Driver},
    metadata,
    model::{AppError, Engine, ErrorKind, Result},
};

#[derive(Debug, Deserialize)]
pub struct ExportTarget {
    pub database: String,
    pub table: Option<Relation>,
}

impl ExportTarget {
    pub fn validate(&self, engine: Engine) -> Result<()> {
        validate_name(&self.database)?;
        if let Some(table) = &self.table {
            table.validate(engine)?;
            if self.database != table.database {
                return Err(invalid("数据库与表的导出范围不一致"));
            }
        }
        Ok(())
    }

    pub fn filename(&self) -> String {
        let label = self
            .table
            .as_ref()
            .map_or(self.database.as_str(), |table| table.name.as_str());
        let safe: String = label
            .chars()
            .take(96)
            .map(|ch| {
                if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                    '_'
                } else {
                    ch
                }
            })
            .collect();
        format!("DataPilot-{}.sql", safe.trim_matches([' ', '.']))
    }
}

#[derive(Debug, Serialize)]
pub struct ExportResult {
    pub path: String,
    pub tables: usize,
    pub rows: u64,
}

#[derive(Serialize)]
#[serde(
    tag = "phase",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ExportProgress {
    Preparing,
    Writing {
        completed_tables: usize,
        total_tables: usize,
        table: String,
        rows: u64,
    },
    Finishing,
}

#[derive(Clone, Copy)]
enum FileMode {
    New,
    Replace,
}

pub fn file_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(ErrorKind::Storage, error.to_string())
}

fn line(writer: &mut impl Write, sql: &str) -> Result<()> {
    writeln!(writer, "{sql}").map_err(file_error)
}

fn output_file(destination: &Path, mode: FileMode) -> Result<BufWriter<tempfile::NamedTempFile>> {
    let folder = destination
        .parent()
        .ok_or_else(|| invalid("请选择有效的保存目录"))?;
    if matches!(mode, FileMode::New) && destination.exists() {
        return Err(invalid("目标文件已存在，请选择新文件名"));
    }
    let temp = tempfile::NamedTempFile::new_in(folder).map_err(file_error)?;
    Ok(BufWriter::with_capacity(128 * 1024, temp))
}

fn finish_file(
    mut writer: BufWriter<tempfile::NamedTempFile>,
    destination: &Path,
    mode: FileMode,
) -> Result<()> {
    writer.flush().map_err(file_error)?;
    let temp = writer.into_inner().map_err(file_error)?;
    temp.as_file().sync_all().map_err(file_error)?;
    match mode {
        FileMode::New => temp.persist_noclobber(destination),
        FileMode::Replace => temp.persist(destination),
    }
    .map_err(file_error)?;
    Ok(())
}

#[cfg(test)]
mod file_tests {
    use super::*;

    #[test]
    fn replaces_existing_export_only_after_finishing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("export.sql");
        std::fs::write(&path, "previous export").unwrap();

        let mut writer = output_file(&path, FileMode::Replace).unwrap();
        writer.write_all(b"incomplete export").unwrap();
        drop(writer);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "previous export");
        assert!(output_file(&path, FileMode::New).is_err());

        let mut writer = output_file(&path, FileMode::Replace).unwrap();
        writer.write_all(b"new export").unwrap();
        finish_file(writer, &path, FileMode::Replace).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new export");
    }
}

pub fn save_data(destination: &Path, bytes: &[u8]) -> Result<()> {
    let mut writer = output_file(destination, FileMode::New)?;
    writer.write_all(bytes).map_err(file_error)?;
    finish_file(writer, destination, FileMode::New)
}

pub fn save_script(destination: &Path, sql: &str) -> Result<()> {
    if sql.len() > crate::query::MAX_SCRIPT_BYTES {
        return Err(invalid("SQL 文件上限为 8 MiB"));
    }
    save_data(destination, sql.as_bytes())
}

pub fn copy_result_csv(destination: &Path, source: &mut std::fs::File) -> Result<()> {
    use std::io::Seek;
    source.rewind().map_err(file_error)?;
    let mut writer = output_file(destination, FileMode::New)?;
    std::io::copy(source, &mut writer).map_err(file_error)?;
    finish_file(writer, destination, FileMode::New)
}

pub(crate) fn csv_record<'a>(
    out: &mut impl Write,
    fields: impl IntoIterator<Item = Option<&'a str>>,
) -> Result<()> {
    for (index, field) in fields.into_iter().enumerate() {
        if index != 0 {
            out.write_all(b",").map_err(file_error)?;
        }
        if let Some(value) = field {
            write!(out, "\"{}\"", value.replace('"', "\"\"")).map_err(file_error)?;
        }
    }
    out.write_all(b"\r\n").map_err(file_error)
}

pub fn write_result_csv(destination: &Path, columns: &[String], rows: &[TextRow]) -> Result<()> {
    if columns.is_empty() || rows.len() > 1000 || rows.iter().any(|row| row.len() != columns.len())
    {
        return Err(invalid("查询结果格式无效"));
    }
    let mut writer = output_file(destination, FileMode::New)?;
    writer.write_all(b"\xEF\xBB\xBF").map_err(file_error)?;
    csv_record(
        &mut writer,
        columns.iter().map(|column| Some(column.as_str())),
    )?;
    for row in rows {
        csv_record(&mut writer, row.iter().map(Option::as_deref))?;
    }
    finish_file(writer, destination, FileMode::New)
}

pub async fn write_table_csv(
    driver: &mut Driver,
    engine: Engine,
    table: &Relation,
    options: &GridOptions,
    destination: &Path,
) -> Result<ExportResult> {
    let columns = metadata::columns(driver, engine, table).await?;
    let (condition, order, parameters) = dataset::grid_clauses(
        engine,
        &columns,
        &dataset::primary_indexes(&columns),
        options,
    )?;
    let select = columns
        .iter()
        .map(|column| column.projection(engine, false))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT {select} FROM {}{condition}{order}",
        table.qualified(engine)
    );
    let mut writer = output_file(destination, FileMode::New)?;
    writer.write_all(b"\xEF\xBB\xBF").map_err(file_error)?;
    csv_record(
        &mut writer,
        columns.iter().map(|column| Some(column.name.as_str())),
    )?;
    let mut rows = 0;
    driver
        .visit_text(&sql, &parameters, |mut cells| {
            for (column, value) in columns.iter().zip(&mut cells) {
                if engine != Engine::Postgres && column.binary(engine) {
                    if let Some(value) = value {
                        value.insert_str(0, "0x");
                    }
                }
            }
            csv_record(&mut writer, cells.iter().map(Option::as_deref))?;
            rows += 1;
            Ok(())
        })
        .await?;
    finish_file(writer, destination, FileMode::New)?;
    Ok(ExportResult {
        path: destination.to_string_lossy().into_owned(),
        rows,
        tables: 1,
    })
}

const TABLES_MYSQL: &str = "
SELECT CONVERT(TABLE_NAME USING utf8mb4) COLLATE utf8mb4_general_ci
FROM information_schema.TABLES
WHERE BINARY TABLE_SCHEMA = BINARY ? AND TABLE_TYPE = 'BASE TABLE'
ORDER BY TABLE_NAME";

const TABLES_POSTGRES: &str = "
SELECT n.nspname::text, c.relname::text
FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
WHERE c.relkind IN ('r','p','f') AND NOT c.relispartition
  AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'
  AND NOT EXISTS (
      SELECT 1 FROM pg_catalog.pg_depend d
      WHERE d.classid = 'pg_class'::regclass AND d.objid = c.oid AND d.deptype = 'e'
  )
ORDER BY n.nspname, c.relname";

const TABLES_SQL_SERVER: &str = "
SELECT s.name, t.name FROM sys.tables t
JOIN sys.schemas s ON s.schema_id = t.schema_id
WHERE t.is_ms_shipped = 0 AND t.temporal_type <> 1 ORDER BY s.name, t.name";

async fn tables(
    driver: &mut Driver,
    engine: Engine,
    target: &ExportTarget,
) -> Result<Vec<Relation>> {
    if let Some(table) = &target.table {
        return Ok(vec![table.clone()]);
    }
    let rows = match engine {
        Engine::Mysql => driver.text_rows(TABLES_MYSQL, &[&target.database]).await?,
        Engine::Postgres => driver.text_rows(TABLES_POSTGRES, &[]).await?,
        Engine::SqlServer => driver.text_rows(TABLES_SQL_SERVER, &[]).await?,
    };
    rows.into_iter()
        .map(|row| {
            let (schema, name) = if engine == Engine::Mysql {
                (None, required(&row, 0)?.to_owned())
            } else {
                (
                    Some(required(&row, 0)?.to_owned()),
                    required(&row, 1)?.to_owned(),
                )
            };
            Ok(Relation {
                database: target.database.clone(),
                schema,
                name,
            })
        })
        .collect()
}

const POSTGRES_TABLE: &str = "
SELECT c.relkind::text, c.relpersistence::text,
       (c.relispartition OR EXISTS (SELECT 1 FROM pg_catalog.pg_inherits WHERE inhrelid = c.oid))::text
FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
WHERE n.nspname = $1 AND c.relname = $2";

const POSTGRES_SEQUENCES: &str = "
SELECT a.attname::text, quote_ident(n.nspname) || '.' || quote_ident(s.relname),
       format_type(q.seqtypid, NULL), q.seqstart::text, q.seqincrement::text,
       q.seqmin::text, q.seqmax::text, q.seqcache::text, q.seqcycle::text, d.deptype::text
FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace cn ON cn.oid = c.relnamespace
JOIN pg_catalog.pg_depend d ON d.refobjid = c.oid AND d.refclassid = 'pg_class'::regclass
     AND d.classid = 'pg_class'::regclass AND d.deptype IN ('a', 'i')
JOIN pg_catalog.pg_attribute a ON a.attrelid = c.oid AND a.attnum = d.refobjsubid
JOIN pg_catalog.pg_class s ON s.oid = d.objid AND s.relkind = 'S'
JOIN pg_catalog.pg_namespace n ON n.oid = s.relnamespace
JOIN pg_catalog.pg_sequence q ON q.seqrelid = s.oid
WHERE cn.nspname = $1 AND c.relname = $2 ORDER BY a.attnum";

const POSTGRES_RULES: &str = "
SELECT con.conname::text, pg_get_constraintdef(con.oid), (con.contype = 'f')::text
FROM pg_catalog.pg_constraint con JOIN pg_catalog.pg_class c ON c.oid = con.conrelid
JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
WHERE n.nspname = $1 AND c.relname = $2 AND con.contype IN ('p','u','f','c','x')
ORDER BY con.conname";

const POSTGRES_INDEXES: &str = "
SELECT pg_get_indexdef(i.indexrelid)
FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class c ON c.oid = i.indrelid
JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
WHERE n.nspname = $1 AND c.relname = $2 AND i.indisvalid
  AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_constraint con WHERE con.conindid = i.indexrelid AND con.conrelid = c.oid AND con.contype IN ('p','u','x'))
ORDER BY i.indexrelid";

const SQL_SERVER_TABLE: &str = "
SELECT CASE WHEN t.temporal_type <> 0 OR t.is_memory_optimized = 1 OR t.is_filetable = 1
         THEN N'1' ELSE N'0' END
FROM sys.tables t JOIN sys.schemas s ON s.schema_id = t.schema_id
WHERE s.name = @P1 AND t.name = @P2";

const SQL_SERVER_INDEXES: &str = "
SELECT i.name, CONVERT(nvarchar(1), i.is_primary_key), CONVERT(nvarchar(1), i.is_unique_constraint),
       CONVERT(nvarchar(1), i.is_unique), i.type_desc, i.filter_definition,
       STUFF((
           SELECT N', ' + QUOTENAME(c.name) + CASE WHEN k.is_descending_key = 1 THEN N' DESC' ELSE N' ASC' END
           FROM sys.index_columns k JOIN sys.columns c ON c.object_id = k.object_id AND c.column_id = k.column_id
           WHERE k.object_id = i.object_id AND k.index_id = i.index_id AND k.key_ordinal > 0
           ORDER BY k.key_ordinal FOR XML PATH(''), TYPE).value('.', 'nvarchar(max)'), 1, 2, N''),
       STUFF((
           SELECT N', ' + QUOTENAME(c.name)
           FROM sys.index_columns k JOIN sys.columns c ON c.object_id = k.object_id AND c.column_id = k.column_id
           WHERE k.object_id = i.object_id AND k.index_id = i.index_id AND k.is_included_column = 1
           ORDER BY k.index_column_id FOR XML PATH(''), TYPE).value('.', 'nvarchar(max)'), 1, 2, N'')
FROM sys.tables t JOIN sys.schemas s ON s.schema_id = t.schema_id
JOIN sys.indexes i ON i.object_id = t.object_id
WHERE s.name = @P1 AND t.name = @P2 AND i.type IN (1, 2) AND i.is_hypothetical = 0 AND i.is_disabled = 0
ORDER BY i.index_id";

const SQL_SERVER_CHECKS: &str = "
SELECT c.name, c.definition, CONVERT(nvarchar(1), c.is_not_trusted), CONVERT(nvarchar(1), c.is_disabled),
       CONVERT(nvarchar(1), c.is_not_for_replication)
FROM sys.tables t JOIN sys.schemas s ON s.schema_id = t.schema_id
JOIN sys.check_constraints c ON c.parent_object_id = t.object_id
WHERE s.name = @P1 AND t.name = @P2 ORDER BY c.name";

const SQL_SERVER_FOREIGN: &str = "
SELECT f.name, rs.name, rt.name,
       STUFF((
           SELECT N', ' + QUOTENAME(c.name) FROM sys.foreign_key_columns k
           JOIN sys.columns c ON c.object_id = k.parent_object_id AND c.column_id = k.parent_column_id
           WHERE k.constraint_object_id = f.object_id ORDER BY k.constraint_column_id
           FOR XML PATH(''), TYPE).value('.', 'nvarchar(max)'), 1, 2, N''),
       STUFF((
           SELECT N', ' + QUOTENAME(c.name) FROM sys.foreign_key_columns k
           JOIN sys.columns c ON c.object_id = k.referenced_object_id AND c.column_id = k.referenced_column_id
           WHERE k.constraint_object_id = f.object_id ORDER BY k.constraint_column_id
           FOR XML PATH(''), TYPE).value('.', 'nvarchar(max)'), 1, 2, N''),
       REPLACE(f.delete_referential_action_desc, '_', ' '), REPLACE(f.update_referential_action_desc, '_', ' '),
       CONVERT(nvarchar(1), f.is_not_trusted), CONVERT(nvarchar(1), f.is_disabled), CONVERT(nvarchar(1), f.is_not_for_replication)
FROM sys.tables t JOIN sys.schemas s ON s.schema_id = t.schema_id
JOIN sys.foreign_keys f ON f.parent_object_id = t.object_id
JOIN sys.tables rt ON rt.object_id = f.referenced_object_id
JOIN sys.schemas rs ON rs.schema_id = rt.schema_id
WHERE s.name = @P1 AND t.name = @P2 ORDER BY f.name";

#[derive(Default)]
pub(crate) struct Deferred {
    pub local: Vec<String>,
    pub foreign: Vec<String>,
}

fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn hex(bytes: impl IntoIterator<Item = u8>) -> String {
    let mut output = String::new();
    for byte in bytes {
        write!(output, "{byte:02X}").expect("writing into a string");
    }
    output
}

pub(crate) fn sql_value(engine: Engine, binary: bool, cell: Option<&str>) -> Result<String> {
    let Some(value) = cell else {
        return Ok("NULL".into());
    };
    if engine != Engine::Postgres && binary {
        if !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(database_error("数据库返回了无效的二进制字段"));
        }
        return Ok(match engine {
            Engine::Mysql if value.len() % 2 != 0 => format!("X'0{value}'"),
            Engine::Mysql => format!("X'{value}'"),
            Engine::SqlServer => format!("0x{value}"),
            Engine::Postgres => unreachable!(),
        });
    }
    Ok(match engine {
        Engine::Mysql => format!("CONVERT(X'{}' USING utf8mb4)", hex(value.bytes())),
        Engine::Postgres => literal(value),
        Engine::SqlServer => {
            if value.chars().any(char::is_control) {
                let bytes = value.encode_utf16().flat_map(u16::to_le_bytes);
                format!("CONVERT(nvarchar(max), 0x{})", hex(bytes))
            } else {
                format!("N{}", literal(value))
            }
        }
    })
}

async fn postgres_definition(
    driver: &mut Driver,
    table: &Relation,
    columns: &mut [Column],
    writer: &mut (impl Write + Send),
    deferred: &mut Deferred,
    include_sequence_values: bool,
) -> Result<()> {
    let schema = table.schema.as_deref().unwrap_or_default();
    let params = [schema, table.name.as_str()];
    let info = driver.text_rows(POSTGRES_TABLE, &params).await?;
    let info = info
        .first()
        .ok_or_else(|| database_error("无法读取 PostgreSQL 表定义"))?;
    if required(info, 0)? != "r" || required(info, 2)? == "true" {
        return Err(database_error(format!(
            "{} 使用分区、继承或外部表，当前无法生成完整的导出",
            table.name
        )));
    }
    let kind = if required(info, 1)? == "u" {
        "UNLOGGED "
    } else {
        ""
    };
    let name = table.qualified(Engine::Postgres);
    let sequences = driver.text_rows(POSTGRES_SEQUENCES, &params).await?;
    for row in sequences {
        let column_name = required(&row, 0)?;
        let seq = required(&row, 1)?;
        let props = format!(
            "START WITH {} INCREMENT BY {} MINVALUE {} MAXVALUE {} CACHE {}{}",
            required(&row, 3)?,
            required(&row, 4)?,
            required(&row, 5)?,
            required(&row, 6)?,
            required(&row, 7)?,
            if required(&row, 8)? == "true" {
                " CYCLE"
            } else {
                " NO CYCLE"
            }
        );
        if required(&row, 9)? == "i" {
            let column = columns
                .iter_mut()
                .find(|col| col.name == column_name)
                .ok_or_else(|| database_error("标识列的序列定义不完整"))?;
            let position = column
                .definition
                .rfind(" AS IDENTITY")
                .ok_or_else(|| database_error("标识列的序列定义不完整"))?
                + " AS IDENTITY".len();
            column
                .definition
                .insert_str(position, &format!(" (SEQUENCE NAME {seq} {props})"));
        } else {
            line(
                writer,
                &format!("CREATE SEQUENCE {seq} AS {} {props};", required(&row, 2)?),
            )?;
            deferred.local.push(format!(
                "ALTER SEQUENCE {seq} OWNED BY {name}.{};",
                ident(Engine::Postgres, column_name)
            ));
        }
        if include_sequence_values {
            let state = driver
                .text_rows(
                    &format!("SELECT last_value::text, is_called::text FROM {seq}"),
                    &[],
                )
                .await?;
            let state = state
                .first()
                .ok_or_else(|| database_error("无法读取序列值"))?;
            deferred.local.push(format!(
                "SELECT pg_catalog.setval({}, {}, {});",
                literal(seq),
                required(state, 0)?,
                required(state, 1)?
            ));
        }
    }
    write_table(writer, kind, &name, columns)?;
    for row in driver.text_rows(POSTGRES_RULES, &params).await? {
        let constraint = ident(Engine::Postgres, required(&row, 0)?);
        let statement = format!(
            "ALTER TABLE {name} ADD CONSTRAINT {constraint} {};",
            required(&row, 1)?
        );
        if required(&row, 2)? == "true" {
            deferred.foreign.push(statement);
        } else {
            deferred.local.push(statement);
        }
    }
    for row in driver.text_rows(POSTGRES_INDEXES, &params).await? {
        deferred.local.push(format!("{};", required(&row, 0)?));
    }
    Ok(())
}

pub(crate) async fn sql_server_definition(
    driver: &mut Driver,
    target: &Relation,
    table: &Relation,
    columns: &[Column],
    writer: &mut (impl Write + Send),
    deferred: &mut Deferred,
) -> Result<()> {
    let schema = table.schema.as_deref().unwrap_or_default();
    let params = [schema, table.name.as_str()];
    let info = driver.text_rows(SQL_SERVER_TABLE, &params).await?;
    if info
        .first()
        .and_then(|row| row.first())
        .and_then(Option::as_deref)
        != Some("0")
    {
        return Err(database_error(format!(
            "{} 使用系统时态、文件表或内存优化，当前无法生成完整的导出",
            table.name
        )));
    }
    let name = target.qualified(Engine::SqlServer);
    write_table(writer, "", &name, columns)?;
    for row in driver.text_rows(SQL_SERVER_INDEXES, &params).await? {
        let index = ident(Engine::SqlServer, required(&row, 0)?);
        let kind = required(&row, 4)?;
        let keys = required(&row, 6)?;
        let statement = if required(&row, 1)? == "1" {
            format!("ALTER TABLE {name} ADD CONSTRAINT {index} PRIMARY KEY {kind} ({keys});")
        } else if required(&row, 2)? == "1" {
            format!("ALTER TABLE {name} ADD CONSTRAINT {index} UNIQUE {kind} ({keys});")
        } else {
            let unique = if required(&row, 3)? == "1" {
                "UNIQUE "
            } else {
                ""
            };
            let include = row
                .get(7)
                .and_then(Option::as_deref)
                .map(|cols| format!(" INCLUDE ({cols})"))
                .unwrap_or_default();
            let filter = row
                .get(5)
                .and_then(Option::as_deref)
                .map(|value| format!(" WHERE {value}"))
                .unwrap_or_default();
            format!("CREATE {unique}{kind} INDEX {index} ON {name} ({keys}){include}{filter};")
        };
        deferred.local.push(statement);
    }
    for row in driver.text_rows(SQL_SERVER_CHECKS, &params).await? {
        let constraint = ident(Engine::SqlServer, required(&row, 0)?);
        let disabled = required(&row, 3)? == "1";
        let validation = if disabled || required(&row, 2)? == "1" {
            "NOCHECK"
        } else {
            "CHECK"
        };
        let replication = if required(&row, 4)? == "1" {
            " NOT FOR REPLICATION"
        } else {
            ""
        };
        deferred.local.push(format!("ALTER TABLE {name} WITH {validation} ADD CONSTRAINT {constraint} CHECK{replication} {};", required(&row, 1)?));
        if disabled {
            deferred.local.push(format!(
                "ALTER TABLE {name} NOCHECK CONSTRAINT {constraint};"
            ));
        }
    }
    for row in driver.text_rows(SQL_SERVER_FOREIGN, &params).await? {
        let constraint = ident(Engine::SqlServer, required(&row, 0)?);
        let references = format!(
            "{}.{}",
            ident(
                Engine::SqlServer,
                if required(&row, 1)? == schema {
                    target.schema.as_deref().unwrap_or(schema)
                } else {
                    required(&row, 1)?
                }
            ),
            ident(Engine::SqlServer, required(&row, 2)?)
        );
        let disabled = required(&row, 8)? == "1";
        let validation = if disabled || required(&row, 7)? == "1" {
            "NOCHECK"
        } else {
            "CHECK"
        };
        let replication = if required(&row, 9)? == "1" {
            " NOT FOR REPLICATION"
        } else {
            ""
        };
        deferred.foreign.push(format!(
            "ALTER TABLE {name} WITH {validation} ADD CONSTRAINT {constraint} FOREIGN KEY ({}) REFERENCES {references} ({}) ON DELETE {} ON UPDATE {}{replication};",
            required(&row, 3)?, required(&row, 4)?, required(&row, 5)?, required(&row, 6)?
        ));
        if disabled {
            deferred.foreign.push(format!(
                "ALTER TABLE {name} NOCHECK CONSTRAINT {constraint};"
            ));
        }
    }
    Ok(())
}

fn write_table(writer: &mut impl Write, kind: &str, name: &str, columns: &[Column]) -> Result<()> {
    let definitions = columns
        .iter()
        .map(|column| column.definition.as_str())
        .collect::<Vec<_>>()
        .join(",\n    ");
    line(
        writer,
        &format!("CREATE {kind}TABLE {name} (\n    {definitions}\n);"),
    )
}

async fn stream_data(
    driver: &mut Driver,
    engine: Engine,
    table: &Relation,
    columns: &[Column],
    writer: &mut (impl Write + Send),
    mut report_rows: impl FnMut(u64) + Send,
) -> Result<u64> {
    let name = table.qualified(engine);
    let columns: Vec<_> = columns.iter().filter(|column| !column.generated).collect();
    let identity = columns.iter().any(|column| column.identity);
    if identity && engine == Engine::SqlServer {
        line(writer, &format!("SET IDENTITY_INSERT {name} ON;"))?;
    }
    let mut rows = 0u64;
    let (query, prefix) = if columns.is_empty() {
        (
            format!(
                "SELECT {} FROM {name}",
                if engine == Engine::SqlServer {
                    "N'1'"
                } else {
                    "'1'"
                }
            ),
            match engine {
                Engine::Mysql => format!("INSERT INTO {name} () VALUES ();"),
                _ => format!("INSERT INTO {name} DEFAULT VALUES;"),
            },
        )
    } else {
        let names = columns
            .iter()
            .map(|column| ident(engine, &column.name))
            .collect::<Vec<_>>()
            .join(", ");
        let projection = columns
            .iter()
            .map(|column| column.projection(engine, false))
            .collect::<Vec<_>>()
            .join(", ");
        let override_identity = if engine == Engine::Postgres && identity {
            " OVERRIDING SYSTEM VALUE"
        } else {
            ""
        };
        (
            format!("SELECT {projection} FROM {name}"),
            format!("INSERT INTO {name} ({names}){override_identity} VALUES "),
        )
    };
    driver
        .visit_text(&query, &[], |row| {
            if columns.is_empty() {
                line(writer, &prefix)?;
            } else {
                let values = columns
                    .iter()
                    .zip(&row)
                    .map(|(column, value)| {
                        sql_value(engine, column.binary(engine), value.as_deref())
                    })
                    .collect::<Result<Vec<_>>>()?;
                write!(writer, "{prefix}(").map_err(file_error)?;
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        write!(writer, ", ").map_err(file_error)?;
                    }
                    write!(writer, "{value}").map_err(file_error)?;
                }
                line(writer, ");")?;
            }
            rows += 1;
            report_rows(rows);
            Ok(())
        })
        .await?;
    if identity && engine == Engine::SqlServer {
        line(writer, &format!("SET IDENTITY_INSERT {name} OFF;"))?;
    }
    Ok(rows)
}

pub(crate) async fn mysql_definition(
    driver: &mut Driver,
    target: &Relation,
    table: &Relation,
    writer: &mut impl Write,
) -> Result<()> {
    let engine = Engine::Mysql;
    let query = format!("SHOW CREATE TABLE {}", table.qualified(engine));
    let Driver::Mysql(connection) = driver else {
        return Err(database_error("MySQL 导出连接无效"));
    };
    let definition = connection
        .fetch_one(query.as_str())
        .await
        .map_err(sqlx_error)?;
    let sql: String = definition.try_get_unchecked(1).map_err(sqlx_error)?;
    let header = format!("CREATE TABLE {} ", ident(engine, &table.name));
    let body = sql
        .strip_prefix(&header)
        .filter(|body| body.starts_with('('))
        .ok_or_else(|| database_error(format!("无法识别 MySQL 表 {} 的建表语句", table.name)))?;
    line(
        writer,
        &format!("CREATE TABLE {} {body};", target.qualified(engine)),
    )
}

pub async fn table_ddl(driver: &mut Driver, engine: Engine, table: &Relation) -> Result<String> {
    let mut output = Vec::new();
    let mut deferred = Deferred::default();
    match engine {
        Engine::Mysql => {
            driver
                .execute_fixed("SET SESSION sql_quote_show_create = 1")
                .await?;
            mysql_definition(driver, table, table, &mut output).await?;
        }
        Engine::Postgres | Engine::SqlServer => {
            if engine == Engine::Postgres {
                driver
                    .execute_fixed("SET search_path TO pg_catalog")
                    .await?;
            }
            let mut columns = metadata::columns(driver, engine, table).await?;
            if columns.iter().any(|column| column.unsupported) {
                return Err(database_error("表包含当前无法生成建表脚本的字段类型或属性"));
            }
            if engine == Engine::Postgres {
                postgres_definition(
                    driver,
                    table,
                    &mut columns,
                    &mut output,
                    &mut deferred,
                    false,
                )
                .await?;
            } else {
                sql_server_definition(driver, table, table, &columns, &mut output, &mut deferred)
                    .await?;
            }
        }
    }
    for statement in deferred.local.iter().chain(&deferred.foreign) {
        line(&mut output, statement)?;
    }
    String::from_utf8(output).map_err(file_error)
}

pub(crate) const SQL_HEADER: &str = "-- DataPilot SQL export: table definitions and data.";

pub(crate) const MYSQL_START: &str = "SET NAMES utf8mb4;\nSET @datapilot_fk = @@FOREIGN_KEY_CHECKS, @datapilot_mode = @@SQL_MODE, @datapilot_zone = @@time_zone;\nSET FOREIGN_KEY_CHECKS = 0;\nSET time_zone = '+00:00';\nSET SQL_MODE = CONCAT_WS(',', NULLIF(@@SQL_MODE, ''), 'NO_AUTO_VALUE_ON_ZERO');";

pub(crate) const MYSQL_END: &str = "\nSET FOREIGN_KEY_CHECKS = @datapilot_fk;\nSET SQL_MODE = @datapilot_mode;\nSET time_zone = @datapilot_zone;";

pub async fn write_sql(
    driver: &mut Driver,
    engine: Engine,
    target: &ExportTarget,
    destination: &Path,
    progress: impl Fn(ExportProgress) + Send + Sync,
) -> Result<ExportResult> {
    target.validate(engine)?;
    let mut writer = output_file(destination, FileMode::Replace)?;
    line(&mut writer, SQL_HEADER)?;
    match engine {
        Engine::Mysql => {
            driver
                .execute_fixed("SET SESSION sql_quote_show_create = 1")
                .await?;
            driver
                .execute_fixed("SET SESSION time_zone = '+00:00'")
                .await?;
            driver
                .execute_fixed("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
                .await?;
            driver
                .execute_fixed("START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY")
                .await?;
            line(&mut writer, MYSQL_START)?;
            if target.table.is_none() {
                let db = ident(engine, &target.database);
                line(&mut writer, &format!("CREATE DATABASE IF NOT EXISTS {db};"))?;
            }
        }
        Engine::Postgres => {
            for sql in [
                "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY",
                "SET LOCAL search_path TO pg_catalog",
                "SET LOCAL bytea_output TO 'hex'",
                "SET LOCAL DateStyle TO 'ISO, YMD'",
                "SET LOCAL IntervalStyle TO 'postgres'",
                "SET LOCAL extra_float_digits TO 3",
            ] {
                driver.execute_fixed(sql).await?;
            }
            line(&mut writer, "BEGIN;\nSET LOCAL standard_conforming_strings = on;\nSET LOCAL search_path TO pg_catalog;\nSET LOCAL DateStyle TO 'ISO, YMD';\nSET LOCAL IntervalStyle TO 'postgres';")?;
        }
        Engine::SqlServer => {
            line(
                &mut writer,
                "SET NOCOUNT ON;\nSET XACT_ABORT ON;\nBEGIN TRANSACTION;",
            )?;
        }
    }

    let tables = tables(driver, engine, target).await?;
    let mut deferred = Deferred::default();
    let mut namespaces = std::collections::BTreeSet::new();
    let mut rows = 0u64;
    for (completed_tables, table) in tables.iter().enumerate() {
        let table_name = table.qualified(engine);
        let report = |completed_tables, rows| {
            progress(ExportProgress::Writing {
                completed_tables,
                total_tables: tables.len(),
                table: table_name.clone(),
                rows,
            });
        };
        report(completed_tables, rows);
        let mut last_update = Instant::now();
        let mut columns = metadata::columns(driver, engine, table).await?;
        if let Some(column) = columns.iter().find(|column| column.unsupported) {
            return Err(database_error(format!(
                "{} 的字段 {} 使用当前导出不支持的类型或属性",
                table.name, column.name
            )));
        }
        line(&mut writer, "")?;
        if let Some(schema) = &table.schema {
            if namespaces.insert(schema) {
                let schema_ident = ident(engine, schema);
                match engine {
                    Engine::Postgres => line(
                        &mut writer,
                        &format!("CREATE SCHEMA IF NOT EXISTS {schema_ident};"),
                    )?,
                    Engine::SqlServer => line(
                        &mut writer,
                        &format!(
                            "IF SCHEMA_ID(N{}) IS NULL EXEC(N{});",
                            literal(schema),
                            literal(&format!("CREATE SCHEMA {schema_ident}"))
                        ),
                    )?,
                    Engine::Mysql => {}
                }
            }
        }
        match engine {
            Engine::Mysql => mysql_definition(driver, table, table, &mut writer).await?,
            Engine::Postgres => {
                postgres_definition(
                    driver,
                    table,
                    &mut columns,
                    &mut writer,
                    &mut deferred,
                    true,
                )
                .await?
            }
            Engine::SqlServer => {
                sql_server_definition(driver, table, table, &columns, &mut writer, &mut deferred)
                    .await?
            }
        }
        let table_rows = stream_data(driver, engine, table, &columns, &mut writer, |table_rows| {
            if last_update.elapsed() >= Duration::from_millis(250) {
                report(completed_tables, rows + table_rows);
                last_update = Instant::now();
            }
        })
        .await?;
        rows += table_rows;
        report(completed_tables + 1, rows);
    }

    progress(ExportProgress::Finishing);
    for statement in deferred.local.iter().chain(&deferred.foreign) {
        line(&mut writer, statement)?;
    }
    match engine {
        Engine::Mysql => {
            driver.execute_fixed("COMMIT").await?;
            line(&mut writer, MYSQL_END)?;
        }
        Engine::Postgres => {
            driver.execute_fixed("COMMIT").await?;
            line(&mut writer, "\nCOMMIT;")?;
        }
        Engine::SqlServer => line(&mut writer, "\nCOMMIT TRANSACTION;")?,
    }
    finish_file(writer, destination, FileMode::Replace)?;
    Ok(ExportResult {
        path: destination.to_string_lossy().into_owned(),
        tables: tables.len(),
        rows,
    })
}
