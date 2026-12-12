use crate::export::{csv_record, file_error};
use chrono::{NaiveDate, NaiveTime, TimeDelta};
use futures_util::TryStreamExt;
use serde::Serialize;
use sqlx::{Column, Either, Executor, Row, TypeInfo};
use std::{
    io::{BufWriter, Write},
    time::Instant,
};
use tiberius::{ColumnData, QueryItem};

use crate::{
    batches::{self, Batch},
    dataset::{invalid, TextRow},
    driver::{sqlx_error, tds_error, Driver},
    model::{AppError, Result},
};

pub const MAX_SCRIPT_BYTES: usize = 8 * 1024 * 1024;
const MAX_RESULTS: usize = 50;
const MAX_ROWS: usize = 1000;
const MAX_DISPLAY_BYTES: usize = 8 * 1024 * 1024;
const MAX_CELL_CHARS: usize = 4096;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResult {
    pub sets: Vec<ResultSet>,
    pub affected_rows: Option<u64>,
    pub elapsed_ms: u64,
    pub omitted: bool,
    pub error: Option<AppError>,
    pub error_position: Option<usize>,
    pub error_line: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultSet {
    #[serde(skip)]
    pub spool: Option<BufWriter<std::fs::File>>,
    pub csv_id: Option<uuid::Uuid>,
    pub row_count: usize,
    pub columns: Vec<String>,
    pub rows: Vec<TextRow>,
    pub truncated: bool,
}

#[derive(Default)]
struct Collector {
    result: QueryResult,
    current: Option<usize>,
    bytes: usize,
    rows: usize,
    spool_bytes: usize,
}

impl Collector {
    fn begin(&mut self, columns: Vec<String>) {
        self.rows = 1;
        if self.result.sets.len() >= MAX_RESULTS || self.bytes >= MAX_DISPLAY_BYTES {
            self.current = None;
            self.result.omitted = true;
            return;
        }
        self.bytes += columns.iter().map(String::len).sum::<usize>();
        self.current = Some(self.result.sets.len());
        self.result.sets.push(ResultSet {
            columns,
            rows: Vec::new(),
            truncated: false,
            spool: None,
            csv_id: None,
            row_count: 0,
        });
    }

    fn wants_row(&self) -> bool {
        self.current.is_some()
    }

    fn push(&mut self, mut row: TextRow) {
        let Some(index) = self.current else { return };
        let set = &mut self.result.sets[index];
        set.row_count += 1;
        let bytes = row
            .iter()
            .map(|cell| cell.as_ref().map_or(4, String::len) + 8)
            .sum::<usize>();
        let display = set.rows.len() < MAX_ROWS && self.bytes + bytes <= MAX_DISPLAY_BYTES;
        let long = row
            .iter()
            .flatten()
            .any(|cell| cell.chars().nth(MAX_CELL_CHARS).is_some());
        if !display || long || set.truncated {
            // Spill once, before mutating any preview values. A failed spill must not abort a SQL batch.
            if !set.truncated {
                set.spool = start_csv(set).ok();
                set.truncated = true;
            }
            if let Some(writer) = &mut set.spool {
                self.spool_bytes = self.spool_bytes.saturating_add(bytes);
                if self.spool_bytes > 1024 * 1024 * 1024
                    || csv_record(writer, row.iter().map(Option::as_deref)).is_err()
                {
                    set.spool = None;
                }
            }
        }
        if set.rows.len() >= MAX_ROWS || self.bytes >= MAX_DISPLAY_BYTES {
            return;
        }
        for cell in row.iter_mut().flatten() {
            if let Some((end, _)) = cell.char_indices().nth(MAX_CELL_CHARS) {
                cell.truncate(end);
                cell.push('…');
            }
        }
        self.bytes += row
            .iter()
            .map(|cell| cell.as_ref().map_or(4, String::len) + 8)
            .sum::<usize>();
        if self.bytes <= MAX_DISPLAY_BYTES {
            set.rows.push(row);
        }
    }

    fn done(&mut self, count: u64) {
        if self.rows == 0 {
            let sum = self.result.affected_rows.get_or_insert(0);
            *sum = sum.saturating_add(count);
        }
        self.rows = 0;
        self.current = None;
    }
}

fn start_csv(set: &ResultSet) -> Result<BufWriter<std::fs::File>> {
    let mut writer = BufWriter::new(tempfile::tempfile().map_err(file_error)?);
    writer.write_all(b"\xEF\xBB\xBF").map_err(file_error)?;
    csv_record(
        &mut writer,
        set.columns.iter().map(|name| Some(name.as_str())),
    )?;
    for row in &set.rows {
        csv_record(&mut writer, row.iter().map(Option::as_deref))?;
    }
    Ok(writer)
}

fn mysql_steps(node: &serde_json::Value, depth: usize, label: &str, out: &mut Collector) {
    use serde_json::Value;
    if let Value::Array(nodes) = node {
        for sub in nodes {
            mysql_steps(sub, depth, "", out)
        }
        return;
    }
    let Some(map) = node.as_object() else { return };
    let text = |v: &Value| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let cost = &node["cost_info"];
    let mut child_depth = depth;
    if !label.is_empty() {
        out.push(vec![
            Some(depth.to_string()),
            Some(label.to_owned()),
            text(&node["table_name"]),
            text(&node["access_type"]),
            text(&node["key"]),
            text(&node["rows_produced_per_join"]).or_else(|| text(&node["rows_examined_per_scan"])),
            text(&cost["query_cost"])
                .or_else(|| text(&cost["prefix_cost"]))
                .or_else(|| text(&cost["sort_cost"])),
            text(&node["attached_condition"]).or_else(|| text(&node["message"])),
        ]);
        child_depth += 1;
    }
    for (key, sub) in map {
        if matches!(
            key.as_str(),
            "cost_info" | "used_columns" | "used_key_parts" | "possible_keys" | "ref"
        ) {
            continue;
        }
        if sub.is_object()
            || sub
                .as_array()
                .is_some_and(|a| a.iter().any(Value::is_object))
        {
            if sub.is_array() {
                out.push(vec![
                    Some(child_depth.to_string()),
                    Some(key.clone()),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                ]);
                mysql_steps(sub, child_depth + 1, "", out);
            } else {
                mysql_steps(sub, child_depth, key, out)
            }
        }
    }
}

#[test]
fn mysql_cost_and_nested_scans() {
    let mut out = Collector::default();
    out.begin(vec!["field".into(); 8]);
    mysql_steps(
        &serde_json::json!({"query_block":{"cost_info":{"query_cost":"3.75"},"nested_loop":[{"table":{"table_name":"t","rows_examined_per_scan":23,"cost_info":{"prefix_cost":"1.50"}}}]}}),
        0,
        "",
        &mut out,
    );
    let rows = &out.result.sets[0].rows;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0][6].as_deref(), Some("3.75"));
    assert_eq!(rows[2][0].as_deref(), Some("2"));
    assert_eq!(rows[2][5].as_deref(), Some("23"));
}

pub async fn plan(driver: &mut Driver, script: &str) -> Result<QueryResult> {
    if script.len() > MAX_SCRIPT_BYTES {
        return Err(invalid("单次脚本上限为 8 MiB"));
    }
    let sql = script.trim().strip_suffix(';').unwrap_or(script.trim());
    if !sql
        .split_whitespace()
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("select"))
        || sql.contains(';')
        || sql.lines().any(|line| {
            line.split_whitespace()
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case("go"))
        })
    {
        return Err(invalid(
            "执行计划仅支持一条以 SELECT 开头且内部不含分号的查询",
        ));
    }
    match driver {
        Driver::Mysql(_) => {
            let start = Instant::now();
            let rows = driver
                .text_rows(&format!("EXPLAIN FORMAT=JSON {sql}"), &[])
                .await?;
            let json = rows
                .first()
                .and_then(|row| row.first())
                .and_then(Option::as_deref)
                .ok_or_else(|| invalid("未返回执行计划"))?;
            let plan =
                serde_json::from_str(json).map_err(|_| invalid("无法解析 MySQL 执行计划"))?;
            let mut out = Collector::default();
            out.begin(
                [
                    "depth",
                    "operation",
                    "table",
                    "type",
                    "key",
                    "rows",
                    "cost",
                    "condition",
                ]
                .map(str::to_owned)
                .to_vec(),
            );
            mysql_steps(&plan, 0, "", &mut out);
            out.result.elapsed_ms = start.elapsed().as_millis() as u64;
            Ok(out.result)
        }
        Driver::Postgres(_) => run(driver, &format!("EXPLAIN {sql}")).await,
        Driver::SqlServer(_) => {
            driver.execute_fixed("SET SHOWPLAN_ALL ON").await?;
            run(driver, sql).await
        }
    }
}

pub async fn run(driver: &mut Driver, script: &str) -> Result<QueryResult> {
    run_bound(driver, script, &[]).await
}

pub async fn run_bound(
    driver: &mut Driver,
    script: &str,
    values: &[String],
) -> Result<QueryResult> {
    if values.len() > 64 || values.iter().any(|v| v.len() > 65536 || v.contains('\0')) {
        return Err(invalid(
            "最多 64 个参数，每项不超过 64 KiB 且不能包含空字符",
        ));
    }
    if script.trim().is_empty() || script.len() > MAX_SCRIPT_BYTES {
        return Err(invalid("SQL 不能为空，单次脚本上限为 8 MiB"));
    }
    let timer = Instant::now();
    let mut output = Collector::default();
    let result = match driver {
        Driver::Mysql(conn) => {
            // Bind on the dedicated connection so result decoding stays in text mode.
            for (i, value) in values.iter().enumerate() {
                sqlx::query(&format!("SET @datapilot_p{i} = ?"))
                    .bind(value)
                    .execute(&mut *conn)
                    .await
                    .map_err(sqlx_error)?;
            }
            let parts = batches::mysql(script)?;
            mysql(conn, parts, &mut output).await
        }
        Driver::Postgres(conn) => {
            for (i, value) in values.iter().enumerate() {
                sqlx::query("SELECT set_config($1,$2,false)")
                    .bind(format!("datapilot.p{i}"))
                    .bind(value)
                    .execute(&mut *conn)
                    .await
                    .map_err(sqlx_error)?;
            }
            postgres(conn, script, &mut output).await
        }
        Driver::SqlServer(conn) => {
            let parts = batches::sql_server(script)?;
            sql_server(conn, script, parts, values, &mut output).await
        }
    };
    output.result.elapsed_ms = timer.elapsed().as_millis().try_into().unwrap_or(u64::MAX);
    output.result.error = result.err();
    Ok(output.result)
}

async fn mysql(
    conn: &mut sqlx::MySqlConnection,
    parts: Vec<Batch<'_>>,
    output: &mut Collector,
) -> Result<()> {
    for part in parts {
        let mut stream = (&mut *conn).fetch_many(part.sql);
        while let Some(item) = stream.try_next().await.map_err(sqlx_error)? {
            match item {
                Either::Left(done) => output.done(done.rows_affected()),
                Either::Right(row) => {
                    if output.rows == 0 {
                        output.begin(
                            row.columns()
                                .iter()
                                .map(|column| column.name().to_owned())
                                .collect(),
                        );
                    }
                    if output.wants_row() {
                        let values = row
                            .columns()
                            .iter()
                            .enumerate()
                            .map(|(index, column)| {
                                let value: Option<&[u8]> =
                                    row.try_get_unchecked(index).map_err(sqlx_error)?;
                                let ty = column.type_info().name();
                                let binary = matches!(
                                    ty,
                                    "BIT"
                                        | "BINARY"
                                        | "VARBINARY"
                                        | "BLOB"
                                        | "TINYBLOB"
                                        | "MEDIUMBLOB"
                                        | "LONGBLOB"
                                        | "GEOMETRY"
                                        | "VECTOR"
                                );
                                Ok(value.map(|value| {
                                    if binary {
                                        bytes_as_hex(value)
                                    } else {
                                        String::from_utf8_lossy(value).into_owned()
                                    }
                                }))
                            })
                            .collect::<Result<_>>()?;
                        output.push(values);
                    }
                }
            }
        }
    }
    Ok(())
}

async fn postgres(
    conn: &mut sqlx::PgConnection,
    script: &str,
    output: &mut Collector,
) -> Result<()> {
    let mut stream = conn.fetch_many(script);
    while let Some(item) = stream.try_next().await.map_err(|err| {
        if let sqlx::Error::Database(db) = &err {
            if let Some(sqlx::postgres::PgErrorPosition::Original(pos)) = db
                .try_downcast_ref::<sqlx::postgres::PgDatabaseError>()
                .and_then(|e| e.position())
            {
                output.result.error_position = Some(pos);
            }
        }
        sqlx_error(err)
    })? {
        match item {
            Either::Left(done) => output.done(done.rows_affected()),
            Either::Right(row) => {
                if output.rows == 0 {
                    output.begin(
                        row.columns()
                            .iter()
                            .map(|column| column.name().to_owned())
                            .collect(),
                    );
                }
                if output.wants_row() {
                    let values = (0..row.len())
                        .map(|index| row.try_get_unchecked(index).map_err(sqlx_error))
                        .collect::<Result<_>>()?;
                    output.push(values);
                }
            }
        }
    }
    Ok(())
}

async fn sql_server(
    conn: &mut crate::driver::SqlServerClient,
    script: &str,
    parts: Vec<Batch<'_>>,
    values: &[String],
    output: &mut Collector,
) -> Result<()> {
    for part in parts {
        for _ in 0..part.repeat {
            let map = |output: &mut Collector, err| {
                if let tiberius::error::Error::Server(token) = &err {
                    let prefix = part.sql.as_ptr() as usize - script.as_ptr() as usize;
                    output.result.error_line =
                        Some(script[..prefix].matches('\n').count() + token.line() as usize);
                }
                tds_error(err)
            };
            let params = values
                .iter()
                .map(|s| s as &dyn tiberius::ToSql)
                .collect::<Vec<_>>();
            let mut stream = if params.is_empty() {
                conn.simple_query(part.sql).await
            } else {
                conn.query(part.sql, &params).await
            }
            .map_err(|e| map(output, e))?;
            while let Some(item) = stream.try_next().await.map_err(|e| map(output, e))? {
                match item {
                    QueryItem::Metadata(meta) => output.begin(
                        meta.columns()
                            .iter()
                            .map(|column| column.name().to_owned())
                            .collect(),
                    ),
                    QueryItem::Row(row) if output.wants_row() => {
                        output.push(row.into_iter().map(tds_text).collect())
                    }
                    QueryItem::Row(_) => {}
                }
            }
        }
    }
    Ok(())
}

fn bytes_as_hex(value: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::from("0x");
    for byte in value {
        write!(text, "{byte:02X}").expect("write to string");
    }
    text
}

fn date_from(year: i32, days: i64) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, 1, 1)
        .unwrap()
        .checked_add_signed(TimeDelta::days(days))
        .unwrap_or(NaiveDate::MIN)
}

fn time(fragments: u64, units: u64) -> NaiveTime {
    let seconds = fragments / units;
    let nanos = ((fragments % units) * 1_000_000_000) / units;
    NaiveTime::from_num_seconds_from_midnight_opt(seconds as u32, nanos as u32).unwrap_or_default()
}

fn tds_text(data: ColumnData<'_>) -> Option<String> {
    match data {
        ColumnData::U8(v) => v.map(|v| v.to_string()),
        ColumnData::I16(v) => v.map(|v| v.to_string()),
        ColumnData::I32(v) => v.map(|v| v.to_string()),
        ColumnData::I64(v) => v.map(|v| v.to_string()),
        ColumnData::F32(v) => v.map(|v| v.to_string()),
        ColumnData::F64(v) => v.map(|v| v.to_string()),
        ColumnData::Bit(v) => v.map(|v| if v { "1".into() } else { "0".into() }),
        ColumnData::String(v) => v.map(|v| v.into_owned()),
        ColumnData::Guid(v) => v.map(|v| v.to_string()),
        ColumnData::Binary(v) => v.map(|v| bytes_as_hex(&v)),
        ColumnData::Numeric(v) => v.map(|v| v.to_string()),
        ColumnData::Xml(v) => v.map(|v| v.to_string()),
        ColumnData::DateTime(v) => v.map(|v| {
            date_from(1900, v.days().into())
                .and_time(time(v.seconds_fragments().into(), 300))
                .to_string()
        }),
        ColumnData::SmallDateTime(v) => v.map(|v| {
            date_from(1900, v.days().into())
                .and_time(time(u64::from(v.seconds_fragments()) * 60, 1))
                .to_string()
        }),
        ColumnData::Time(v) => {
            v.map(|v| time(v.increments(), 10u64.pow(v.scale().into())).to_string())
        }
        ColumnData::Date(v) => v.map(|v| date_from(1, v.days().into()).to_string()),
        ColumnData::DateTime2(v) => v.map(|v| {
            let t = v.time();
            date_from(1, v.date().days().into())
                .and_time(time(t.increments(), 10u64.pow(t.scale().into())))
                .to_string()
        }),
        ColumnData::DateTimeOffset(v) => v.map(|v| {
            let value = v.datetime2();
            let t = value.time();
            let offset = i64::from(v.offset());
            let utc = date_from(1, value.date().days().into())
                .and_time(time(t.increments(), 10u64.pow(t.scale().into())));
            let local = utc
                .checked_add_signed(TimeDelta::minutes(offset))
                .unwrap_or(utc);
            let sign = if offset < 0 { '-' } else { '+' };
            let offset = offset.unsigned_abs();
            format!("{local}{sign}{:02}:{:02}", offset / 60, offset % 60)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek};

    #[test]
    fn full_csv_contains_preceding_rows_and_unshortened_cells() {
        let mut c = Collector::default();
        c.begin(vec!["id".into()]);
        for i in 0..1002 {
            c.push(vec![Some(i.to_string())]);
        }
        c.begin(vec!["v".into()]);
        c.push(vec![Some("a".repeat(5000))]);
        c.push(vec![Some("b\"c".into())]);
        let mut sets = c.result.sets.into_iter();
        for (i, set) in sets.by_ref().enumerate() {
            assert!(set.truncated);
            let mut file = set.spool.unwrap().into_inner().unwrap();
            file.rewind().unwrap();
            let mut csv = String::new();
            file.read_to_string(&mut csv).unwrap();
            if i == 0 {
                assert_eq!(set.rows.len(), 1000);
                assert_eq!(csv.lines().count(), 1003);
                assert!(csv.ends_with("\"1001\"\r\n"));
            } else {
                assert!(csv.contains(&"a".repeat(5000)));
                assert!(csv.contains("\"b\"\"c\""));
            }
        }
    }
}
