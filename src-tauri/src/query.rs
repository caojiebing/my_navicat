use chrono::{NaiveDate, NaiveTime, TimeDelta};
use futures_util::TryStreamExt;
use serde::Serialize;
use sqlx::{Column, Either, Executor, Row, TypeInfo};
use std::time::Instant;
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
}

#[derive(Serialize)]
pub struct ResultSet {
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
        });
    }

    fn wants_row(&mut self) -> bool {
        if let Some(index) = self.current {
            let set = &mut self.result.sets[index];
            if set.rows.len() < MAX_ROWS && self.bytes < MAX_DISPLAY_BYTES {
                return true;
            }
            set.truncated = true;
        }
        false
    }

    fn push(&mut self, mut row: TextRow) {
        let Some(index) = self.current else { return };
        let set = &mut self.result.sets[index];
        for cell in row.iter_mut().flatten() {
            if let Some((end, _)) = cell.char_indices().nth(MAX_CELL_CHARS) {
                cell.truncate(end);
                cell.push('…');
                set.truncated = true;
            }
        }
        self.bytes += row
            .iter()
            .map(|cell| cell.as_ref().map_or(4, String::len) + 8)
            .sum::<usize>();
        if self.bytes <= MAX_DISPLAY_BYTES {
            set.rows.push(row);
        } else {
            set.truncated = true;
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

pub async fn run(driver: &mut Driver, script: &str) -> Result<QueryResult> {
    if script.trim().is_empty() || script.len() > MAX_SCRIPT_BYTES {
        return Err(invalid("SQL 不能为空，单次脚本上限为 8 MiB"));
    }
    let timer = Instant::now();
    let mut output = Collector::default();
    let result = match driver {
        Driver::Mysql(conn) => {
            let parts = batches::mysql(script)?;
            mysql(conn, parts, &mut output).await
        }
        Driver::Postgres(conn) => postgres(conn, script, &mut output).await,
        Driver::SqlServer(conn) => {
            let parts = batches::sql_server(script)?;
            sql_server(conn, parts, &mut output).await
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
    parts: Vec<Batch<'_>>,
    output: &mut Collector,
) -> Result<()> {
    for part in parts {
        for _ in 0..part.repeat {
            let mut stream = conn.simple_query(part.sql).await.map_err(tds_error)?;
            while let Some(item) = stream.try_next().await.map_err(tds_error)? {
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
    for byte in value.iter().take(MAX_CELL_CHARS / 2 + 1) {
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
