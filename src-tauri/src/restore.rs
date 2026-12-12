use crate::{
    dataset::{ident, invalid, validate_name},
    driver::{sqlx_error, Driver},
    export::{file_error, MYSQL_END, MYSQL_START, SQL_HEADER},
    model::{AppError, Engine, Result},
    session::limited,
};
use std::{
    collections::HashSet,
    fs::OpenOptions,
    io::{BufRead, BufReader, Read, Seek},
    path::Path,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Default, serde::Serialize)]
pub struct Progress {
    checking: bool,
    percent: u64,
    tables: usize,
    rows: u64,
    table: String,
}

fn quote(s: &str) -> String {
    ident(Engine::Mysql, s)
}

fn identifier(input: &str) -> Result<(String, &str)> {
    let mut rest = input.strip_prefix('`').ok_or_else(format_error)?;
    let mut name = String::new();
    loop {
        let (part, tail) = rest.split_once('`').ok_or_else(format_error)?;
        name.push_str(part);
        if let Some(next) = tail.strip_prefix('`') {
            name.push('`');
            rest = next;
        } else {
            validate_name(&name)?;
            return Ok((name, tail));
        }
    }
}
fn format_error() -> AppError {
    invalid("请选择 DataPilot 导出的完整 MySQL 数据库 SQL 文件")
}

// Match only values emitted by export::sql_value, including binary and UTF-8 hex.
fn validate_row(body: &str) -> Result<()> {
    if body == " () VALUES ()" {
        return Ok(());
    }
    let mut rest = body.strip_prefix(" (").ok_or_else(format_error)?;
    let mut columns = 0;
    loop {
        let (_, tail) = identifier(rest)?;
        columns += 1;
        if let Some(values) = tail.strip_prefix(") VALUES (") {
            rest = values.strip_suffix(')').ok_or_else(format_error)?;
            break;
        }
        rest = tail.strip_prefix(", ").ok_or_else(format_error)?;
    }
    for value in rest.split(", ") {
        columns -= 1;
        if value != "NULL" {
            let hex = value
                .strip_prefix("X'")
                .and_then(|s| s.strip_suffix('\''))
                .or_else(|| {
                    value
                        .strip_prefix("CONVERT(X'")
                        .and_then(|s| s.strip_suffix("' USING utf8mb4)"))
                })
                .ok_or_else(format_error)?;
            if hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format_error());
            }
        }
    }
    if columns != 0 {
        return Err(format_error());
    }
    Ok(())
}

// The exporter emits one INSERT per line. Only SHOW CREATE TABLE spans multiple lines.
struct Dump<R> {
    reader: R,
    bytes: u64,
    source: String,
    table: String,
    names: HashSet<String>,
}

impl<R: BufRead> Dump<R> {
    fn open(reader: R) -> Result<Self> {
        let mut dump = Self {
            reader,
            bytes: 0,
            source: String::new(),
            table: String::new(),
            names: HashSet::new(),
        };
        dump.expect(SQL_HEADER)?;
        dump.expect(MYSQL_START)?;
        let mut line = String::new();
        dump.line(&mut line)?;
        let (source, tail) = identifier(
            line.trim_end()
                .strip_prefix("CREATE DATABASE IF NOT EXISTS ")
                .ok_or_else(format_error)?,
        )?;
        if tail != ";" {
            return Err(format_error());
        }
        dump.source = source;
        Ok(dump)
    }

    fn line(&mut self, line: &mut String) -> Result<()> {
        const LIMIT: usize = 256 * 1024 * 1024;
        let n = self
            .reader
            .by_ref()
            .take((LIMIT + 1 - line.len()) as u64)
            .read_line(line)
            .map_err(file_error)?;
        if n == 0 {
            return Err(invalid("SQL 文件不完整，已停止导入"));
        }
        if line.len() > LIMIT {
            return Err(invalid("单条导入语句超过 256 MiB"));
        }
        self.bytes += n as u64;
        Ok(())
    }

    fn expect(&mut self, expected: &str) -> Result<()> {
        for value in expected.lines() {
            let mut line = String::new();
            self.line(&mut line)?;
            if line.trim_end() != value {
                return Err(format_error());
            }
        }
        Ok(())
    }

    fn next(&mut self, target: &str) -> Result<Option<(bool, String)>> {
        let mut line = String::new();
        self.line(&mut line)?;
        if line.trim().is_empty() {
            line.clear();
            self.line(&mut line)?;
            if line.trim_end() == MYSQL_END.trim_start().lines().next().unwrap() {
                for value in MYSQL_END.lines().skip(2) {
                    self.expect(value)?;
                }
                if !self.reader.fill_buf().map_err(file_error)?.is_empty() {
                    return Err(format_error());
                }
                return Ok(None);
            }
        }
        let create = line.starts_with("CREATE TABLE ");
        let prefix = if create {
            "CREATE TABLE "
        } else {
            "INSERT INTO "
        };
        if create {
            while !line.trim_end().ends_with(';') {
                self.line(&mut line)?;
            }
        }
        let input = line
            .trim_end()
            .strip_suffix(';')
            .and_then(|s| s.strip_prefix(prefix))
            .ok_or_else(format_error)?;
        let (db, tail) = identifier(input)?;
        let (name, body) = identifier(tail.strip_prefix('.').ok_or_else(format_error)?)?;
        if db != self.source || !body.starts_with(" (") {
            return Err(format_error());
        }
        if create {
            if !self.names.insert(name.to_lowercase()) {
                return Err(invalid(format!("导出文件中存在重名表：{name}")));
            }
            self.table = name;
        } else if name != self.table {
            return Err(format_error());
        } else {
            validate_row(body)?;
        }
        // Rewrite only the qualified object, never literals, comments or column names.
        let end = line.trim_end().len() - 1 - body.len();
        line.truncate(line.trim_end().len() - 1);
        line.replace_range(
            prefix.len()..end,
            &format!("{}.{}", quote(target), quote(&self.table)),
        );
        Ok(Some((create, line)))
    }
}

pub async fn run(
    driver: &mut Driver,
    path: &Path,
    db: &str,
    create: bool,
    cancel: &CancellationToken,
    seconds: u16,
    report: impl Fn(Progress),
) -> Result<Progress> {
    validate_name(db)?;
    if db.trim() != db
        || db.chars().count() > 64
        || matches!(
            db.to_lowercase().as_str(),
            "mysql" | "sys" | "information_schema" | "performance_schema"
        )
    {
        return Err(invalid("请选择用户数据库"));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // Deny writes and replacements between validation and replay.
    }
    let file = options.open(path).map_err(file_error)?;
    let size = file.metadata().map_err(file_error)?.len().max(1);
    let mut reader = BufReader::new(file);
    let mut dump = Dump::open(&mut reader)?;
    let mut last = Instant::now();
    while dump.next(db)?.is_some() {
        if cancel.is_cancelled() {
            return Err(AppError::cancelled());
        }
        if last.elapsed() >= Duration::from_millis(150) {
            report(Progress {
                checking: true,
                percent: dump.bytes * 100 / size,
                ..Default::default()
            });
            last = Instant::now();
            tokio::task::yield_now().await;
        }
    }
    if !create {
        let objects = limited(
            cancel,
            seconds,
            driver.text_rows(
                "SELECT TABLE_NAME FROM information_schema.TABLES WHERE TABLE_SCHEMA=?",
                &[db],
            ),
        )
        .await?;
        let conflicts: Vec<_> = objects
            .iter()
            .filter_map(|row| row.first()?.as_deref())
            .filter(|name| dump.names.contains(&name.to_lowercase()))
            .collect();
        if !conflicts.is_empty() {
            return Err(invalid(format!(
                "目标库有 {} 个同名对象（{}），未写入。请换库或新建数据库。",
                conflicts.len(),
                conflicts
                    .iter()
                    .take(5)
                    .copied()
                    .collect::<Vec<_>>()
                    .join("、")
            )));
        }
    }
    reader.rewind().map_err(file_error)?;
    let mut dump = Dump::open(&mut reader)?;
    let mut status = Progress::default();
    report(status.clone());
    if create {
        limited(
            cancel,
            seconds,
            driver.execute_fixed(&format!("CREATE DATABASE {}", quote(db))),
        )
        .await?;
    }
    limited(
        cancel,
        seconds,
        driver.execute_fixed(&format!("USE {}", quote(db))),
    )
    .await?;
    for sql in MYSQL_START.lines() {
        limited(cancel, seconds, driver.execute_fixed(sql)).await?;
    }
    let Driver::Mysql(conn) = driver else {
        return Err(format_error());
    };
    while let Some((ddl, sql)) = dump.next(db)? {
        // Prepared protocol accepts one statement only. Avoid caching large, unique INSERTs.
        limited(cancel, seconds, async {
            sqlx::query(&sql)
                .persistent(false)
                .execute(&mut *conn)
                .await
                .map_err(sqlx_error)?;
            Ok(())
        })
        .await
        .map_err(|mut error| {
            error.message = format!(
                "表 {}，已写入 {} 行：{}",
                dump.table, status.rows, error.message
            );
            error
        })?;
        if ddl {
            status.tables += 1;
            status.table = dump.table.clone()
        } else {
            status.rows += 1
        }
        if ddl || last.elapsed() >= Duration::from_millis(150) {
            status.percent = dump.bytes * 100 / size;
            report(status.clone());
            last = Instant::now();
        }
    }
    status.percent = 100;
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(rows: &str) -> String {
        format!("{SQL_HEADER}\n{MYSQL_START}\nCREATE DATABASE IF NOT EXISTS `old`;\n\nCREATE TABLE `old`.`t``1` (\n  `v` text COMMENT '`old`.x;'\n) ENGINE=InnoDB;\n{rows}{MYSQL_END}\n")
    }

    #[test]
    fn remaps_only_identifiers_and_reads_large_rows() {
        let cell =
            crate::export::sql_value(Engine::Mysql, false, Some(&"a".repeat(4 * 1024 * 1024)))
                .unwrap();
        let file = fixture(&format!(
            "INSERT INTO `old`.`t``1` (`v`) VALUES ({cell});\n"
        ));
        let mut dump = Dump::open(file.as_bytes()).unwrap();
        let (ddl, sql) = dump.next("new`db").unwrap().unwrap();
        assert!(ddl && sql.starts_with("CREATE TABLE `new``db`.`t``1`"));
        assert!(sql.contains("COMMENT '`old`.x;'"));
        let (ddl, sql) = dump.next("new`db").unwrap().unwrap();
        assert!(!ddl && sql.starts_with("INSERT INTO `new``db`.`t``1`"));
        assert!(sql.len() > 8 * 1024 * 1024);
        assert!(dump.next("new`db").unwrap().is_none());
    }

    #[test]
    fn rejects_truncation_wrong_target_and_unexpected_statements() {
        for row in [
            "INSERT INTO `other`.`t``1` (`v`) VALUES (NULL);\n",
            "INSERT INTO `old`.`other` (`v`) VALUES (NULL);\n",
            "INSERT INTO `old`.`t``1` (`v`) VALUES (NOW());\n",
            "USE `other`;\n",
        ] {
            let file = fixture(row);
            let mut dump = Dump::open(file.as_bytes()).unwrap();
            dump.next("target").unwrap();
            assert!(dump.next("target").is_err());
        }
        let file = fixture("");
        for broken in [file.replace(MYSQL_END, ""), format!("{file}extra")] {
            let mut dump = Dump::open(broken.as_bytes()).unwrap();
            dump.next("target").unwrap();
            assert!(dump.next("target").is_err());
        }
    }

    #[test]
    fn accepts_null_binary_and_utf8() {
        validate_row(" (`a`, `b`, `c`) VALUES (NULL, X'FE', CONVERT(X'E4B8AD' USING utf8mb4))")
            .unwrap();
        assert!(validate_row(" (`a`) VALUES (NULL, NULL)").is_err());
    }
}
