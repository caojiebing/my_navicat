use crate::{
    dataset::{
        database_error, execute_change, ident, invalid, required, Column, Relation, TextRow,
    },
    driver::Driver,
    export::{self, Deferred},
    metadata,
    model::{Engine, Result},
};
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub database: String,
    schema: Option<String>,
    pub target_database: String,
    target_schema: Option<String>,
    tables: Vec<String>,
    with_data: bool,
}

struct Plan {
    source: Relation,
    target: Relation,
    ddl: String,
    columns: Vec<Column>,
    parents: Vec<String>,
}

impl Request {
    fn relations(&self, name: &str) -> (Relation, Relation) {
        (
            Relation {
                database: self.database.clone(),
                schema: self.schema.clone(),
                name: name.into(),
            },
            Relation {
                database: self.target_database.clone(),
                schema: self.target_schema.clone(),
                name: name.into(),
            },
        )
    }

    pub fn validate(&self, engine: Engine, target: Engine, same: bool) -> Result<()> {
        if engine != target
            || engine == Engine::Postgres
            || (same && self.database == self.target_database)
        {
            return Err(invalid(
                "仅支持不同数据库之间的同类型 MySQL 或 SQL Server 表复制",
            ));
        }
        if self.tables.is_empty()
            || self.tables.iter().collect::<HashSet<_>>().len() != self.tables.len()
        {
            return Err(invalid("请选择不重复的表"));
        }
        for name in &self.tables {
            let (from, to) = self.relations(name);
            from.validate(engine)?;
            to.validate(engine)?;
        }
        Ok(())
    }

    pub async fn run(&self, engine: Engine, src: &mut Driver, dst: &mut Driver) -> Result<u64> {
        let mysql = engine == Engine::Mysql;
        if mysql {
            // Keep SHOW CREATE quoting and literal escapes consistent across servers.
            src.execute_fixed("SET SESSION sql_quote_show_create=1, time_zone='+00:00', sql_mode='NO_AUTO_VALUE_ON_ZERO,STRICT_ALL_TABLES'").await?;
            dst.execute_fixed("SET SESSION time_zone='+00:00', sql_mode='NO_AUTO_VALUE_ON_ZERO,STRICT_ALL_TABLES'").await?;
            src.execute_fixed("START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY")
                .await?;
        } else {
            dst.execute_fixed("SET XACT_ABORT ON; BEGIN TRANSACTION")
                .await?;
        }
        let mut deferred = Deferred::default();
        let mut plans = Vec::new();
        for name in &self.tables {
            let (source, target) = self.relations(name);
            let existing = if mysql {
                dst.text_rows(
                    "SELECT TABLE_NAME FROM information_schema.TABLES WHERE TABLE_SCHEMA=? AND TABLE_NAME=?",
                    &[&target.database, name],
                ).await?
            } else {
                dst.text_rows(
                    "SELECT o.name FROM sys.objects o JOIN sys.schemas s ON o.schema_id=s.schema_id
                     WHERE s.name=@P1 AND o.name=@P2",
                    &[target.schema.as_deref().unwrap_or_default(), name],
                )
                .await?
            };
            if !existing.is_empty() {
                return Err(invalid(format!(
                    "目标库已存在同名对象 {name}，本次未复制任何表"
                )));
            }
            let mut columns = metadata::columns(src, engine, &source).await?;
            if (!mysql || self.with_data) && columns.iter().any(|c| c.unsupported) {
                return Err(invalid(format!("{name} 包含不支持复制的字段类型或属性")));
            }
            let mut output = Vec::new();
            let mut parents = vec![];
            if mysql {
                let storage = src.text_rows(
                    "SELECT ENGINE FROM information_schema.TABLES WHERE BINARY TABLE_SCHEMA=BINARY ? AND BINARY TABLE_NAME=BINARY ?",
                    &[&source.database, name],
                ).await?;
                if !matches!(
                    storage
                        .first()
                        .and_then(|r| r.first())
                        .and_then(Option::as_deref),
                    Some("InnoDB" | "MyISAM" | "MEMORY" | "ARCHIVE")
                ) {
                    return Err(invalid(format!("{name} 的存储引擎不支持直接复制")));
                }
                export::mysql_definition(src, &target, &source, &mut output).await?;
                let keys = src.text_rows(
                    "SELECT DISTINCT REFERENCED_TABLE_NAME FROM information_schema.KEY_COLUMN_USAGE
                     WHERE BINARY TABLE_SCHEMA=BINARY ? AND BINARY TABLE_NAME=BINARY ?
                     AND REFERENCED_TABLE_SCHEMA=TABLE_SCHEMA",
                    &[&source.database, name],
                ).await?;
                for key in keys {
                    let parent = required(&key, 0)?;
                    if parent == name {
                        continue;
                    }
                    if self.tables.iter().any(|n| n == parent) {
                        parents.push(parent.to_owned());
                    } else if dst
                        .text_rows(
                            "SELECT TABLE_NAME FROM information_schema.TABLES
                         WHERE TABLE_SCHEMA=? AND TABLE_NAME=? AND TABLE_TYPE='BASE TABLE'",
                            &[&target.database, parent],
                        )
                        .await?
                        .is_empty()
                    {
                        return Err(invalid(format!("{name} 依赖 {parent}，请一并选择该表")));
                    }
                }
            } else {
                export::sql_server_definition(
                    src,
                    &target,
                    &source,
                    &columns,
                    &mut output,
                    &mut deferred,
                )
                .await?;
            }
            columns.retain(|c| !c.generated);
            plans.push(Plan {
                source,
                target,
                columns,
                parents,
                ddl: String::from_utf8(output).map_err(export::file_error)?,
            });
        }
        // Keep MySQL foreign-key checks enabled. Create and populate parents first.
        let mut ordered = Vec::new();
        let mut done = HashSet::new();
        while !plans.is_empty() {
            let index = plans
                .iter()
                .position(|p| p.parents.iter().all(|n| done.contains(n)))
                .ok_or_else(|| invalid("所选 MySQL 表存在循环外键，无法按依赖顺序复制"))?;
            let plan = plans.remove(index);
            done.insert(plan.source.name.clone());
            ordered.push(plan);
        }
        for plan in &ordered {
            if let Driver::Mysql(conn) = dst {
                sqlx::query(&plan.ddl)
                    .execute(conn)
                    .await
                    .map_err(crate::driver::sqlx_error)?;
            } else {
                dst.execute_fixed(&plan.ddl).await?;
            }
        }
        let mut rows = 0;
        if self.with_data {
            if mysql {
                dst.execute_fixed("START TRANSACTION").await?;
            }
            for plan in &ordered {
                rows += plan.transfer(engine, src, dst).await.map_err(|mut e| {
                    e.message = format!("{} 导入失败，{}", plan.target.name, e.message);
                    e
                })?;
            }
        }
        for sql in deferred.local.iter().chain(&deferred.foreign) {
            dst.execute_fixed(sql).await?;
        }
        // On any earlier error/cancellation the dedicated connection is dropped, rolling back open transactions.
        if !mysql || self.with_data {
            dst.execute_fixed("COMMIT").await?;
        }
        Ok(rows)
    }
}

impl Plan {
    async fn transfer(&self, engine: Engine, src: &mut Driver, dst: &mut Driver) -> Result<u64> {
        let name = self.target.qualified(engine);
        let identity = engine == Engine::SqlServer && self.columns.iter().any(|c| c.identity);
        if identity {
            dst.execute_fixed(&format!("SET IDENTITY_INSERT {name} ON"))
                .await?;
        }
        let projection = if self.columns.is_empty() {
            "N'1'".into()
        } else {
            self.columns
                .iter()
                .map(|c| c.projection(engine, false))
                .collect::<Vec<_>>()
                .join(",")
        };
        let sql = format!("SELECT {projection} FROM {}", self.source.qualified(engine));
        let limit = if self.columns.is_empty() {
            1
        } else {
            (2000 / self.columns.len()).clamp(1, 200)
        };
        let mut batch = Vec::new();
        let mut bytes = 0;
        let mut count = 0;
        let (tx, mut rx) = tokio::sync::mpsc::channel::<TextRow>(4);
        let read = src.visit_async(&sql, &[], move |row| {
            let sender = tx.clone();
            async move {
                sender
                    .send(row)
                    .await
                    .map_err(|_| database_error("写入连接已关闭"))
            }
        });
        let write = async {
            while let Some(row) = rx.recv().await {
                bytes += row.iter().flatten().map(String::len).sum::<usize>();
                batch.push(row);
                count += 1;
                if batch.len() >= limit || bytes >= 1024 * 1024 {
                    self.insert(engine, dst, &batch).await?;
                    batch.clear();
                    bytes = 0;
                }
            }
            if !batch.is_empty() {
                self.insert(engine, dst, &batch).await?;
            }
            Ok(())
        };
        tokio::try_join!(read, write)?;
        if identity {
            dst.execute_fixed(&format!("SET IDENTITY_INSERT {name} OFF"))
                .await?;
        }
        Ok(count)
    }

    async fn insert(&self, engine: Engine, dst: &mut Driver, rows: &[TextRow]) -> Result<()> {
        let name = self.target.qualified(engine);
        let mut params = Vec::new();
        let sql = if self.columns.is_empty() {
            if engine == Engine::Mysql {
                format!("INSERT INTO {name} () VALUES ()")
            } else {
                format!("INSERT INTO {name} DEFAULT VALUES")
            }
        } else {
            let names = self
                .columns
                .iter()
                .map(|c| ident(engine, &c.name))
                .collect::<Vec<_>>()
                .join(",");
            let mut groups = Vec::new();
            for row in rows {
                let mut values = Vec::new();
                for (cell, col) in row.iter().zip(&self.columns) {
                    params.push(cell.as_deref());
                    let index = params.len();
                    values.push(match (engine, col.binary(engine)) {
                        (Engine::Mysql, true) => "UNHEX(?)".into(),
                        (Engine::Mysql, false) => "?".into(),
                        (_, true) => format!("CONVERT(varbinary(max),@P{index},2)"),
                        (_, false) => format!("@P{index}"),
                    });
                }
                groups.push(format!("({})", values.join(",")));
            }
            format!("INSERT INTO {name} ({names}) VALUES {}", groups.join(","))
        };
        if execute_change(dst, &sql, &params).await? != rows.len() as u64 {
            return Err(database_error("目标写入行数与源表不一致"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Request {
        Request {
            database: "src".into(),
            target_database: "dst".into(),
            schema: None,
            target_schema: None,
            tables: vec!["a".into(), "b".into()],
            with_data: true,
        }
    }

    #[test]
    fn rejects_invalid_sources_before_opening_copy_connections() {
        use Engine::*;
        let mut req = request();
        assert!(req.validate(Mysql, Mysql, true).is_ok());
        assert!(req.validate(Mysql, SqlServer, false).is_err());
        assert!(req.validate(Postgres, Postgres, false).is_err());
        req.target_database = req.database.clone();
        assert!(req.validate(Mysql, Mysql, true).is_err());
        assert!(req.validate(Mysql, Mysql, false).is_ok());
        req.tables.push("a".into());
        assert!(req.validate(Mysql, Mysql, false).is_err());
        req.tables.clear();
        assert!(req.validate(Mysql, Mysql, false).is_err());
    }

    #[test]
    fn keeps_source_and_destination_names_separate() {
        use Engine::*;
        let mut req = request();
        let (src, dst) = req.relations("x`y");
        assert_eq!(src.qualified(Mysql), "`src`.`x``y`");
        assert_eq!(dst.qualified(Mysql), "`dst`.`x``y`");
        req.schema = Some("dbo".into());
        assert!(req.validate(SqlServer, SqlServer, false).is_err());
        req.target_schema = Some("sales".into());
        assert!(req.validate(SqlServer, SqlServer, false).is_ok());
        let (src, dst) = req.relations("x]y");
        assert_eq!(src.qualified(SqlServer), "[dbo].[x]]y]");
        assert_eq!(dst.qualified(SqlServer), "[sales].[x]]y]");
    }
}
