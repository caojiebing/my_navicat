use crate::{
    dataset::{ident, invalid, Column, Relation, TextRow},
    export::sql_value,
    model::{Engine, Result},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct SqlColumn {
    name: String,
    primary: bool,
    writable: bool,
    binary: bool,
    unsupported: bool,
}

impl SqlColumn {
    pub fn new(c: &Column, engine: Engine) -> Self {
        Self {
            name: c.name.clone(),
            primary: c.primary.is_some(),
            writable: !c.generated && (!c.identity || engine == Engine::Mysql),
            binary: c.binary(engine),
            unsupported: c.unsupported,
        }
    }

    fn literal(&self, engine: Engine, cell: Option<&str>) -> Result<String> {
        let Some(value) = cell else {
            return Ok("NULL".into());
        };
        if self.unsupported {
            return Err(invalid(format!("字段 {} 不支持复制为 SQL", self.name)));
        }
        if self.binary && engine != Engine::Postgres {
            let hex = value
                .strip_prefix("0x")
                .ok_or_else(|| invalid("二进制预览无效"))?;
            return sql_value(engine, true, Some(hex));
        }
        // Keep ordinary text readable, independent of backslash escape settings.
        match engine {
            Engine::Mysql if !value.contains('\\') && !value.chars().any(char::is_control) => {
                Ok(format!("'{}'", value.replace('\'', "''")))
            }
            Engine::Postgres if value.contains('\\') => Ok(format!(
                "E'{}'",
                value.replace('\\', "\\\\").replace('\'', "''")
            )),
            _ => sql_value(engine, false, cell),
        }
    }
}

#[tauri::command]
pub fn copy_row_sql(
    engine: Engine,
    table: Relation,
    columns: Vec<SqlColumn>,
    row: TextRow,
    kind: String,
) -> Result<String> {
    table.validate(engine)?;
    if columns.len() != row.len() {
        return Err(invalid("行数据不完整"));
    }
    let mut target = table.qualified(engine);
    if engine == Engine::SqlServer {
        target = format!("{}.{target}", ident(engine, &table.database));
    }
    let mut names = vec![];
    let mut values = vec![];
    let mut predicates = vec![];
    let mut assignments = vec![];
    for (col, cell) in columns.iter().zip(&row) {
        let name = ident(engine, &col.name);
        if kind == "INSERT" && col.writable {
            names.push(name);
            values.push(col.literal(engine, cell.as_deref())?);
        } else if kind != "INSERT" && col.primary {
            if cell.is_none() {
                return Err(invalid("主键不完整"));
            }
            predicates.push(format!(
                "{name} = {}",
                col.literal(engine, cell.as_deref())?
            ));
        } else if kind == "UPDATE" && col.writable {
            assignments.push(format!(
                "{name} = {}",
                col.literal(engine, cell.as_deref())?
            ));
        }
    }
    let filter = predicates.join(" AND ");
    match kind.as_str() {
        "INSERT" if !names.is_empty() => Ok(format!(
            "INSERT INTO {target} ({}) VALUES ({});",
            names.join(", "),
            values.join(", ")
        )),
        "UPDATE" if !filter.is_empty() && !assignments.is_empty() => Ok(format!(
            "UPDATE {target} SET {} WHERE {filter};",
            assignments.join(", ")
        )),
        "SELECT" if !filter.is_empty() => Ok(format!("SELECT * FROM {target} WHERE {filter};")),
        _ => Err(invalid("缺少完整主键或可写字段")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn col(name: &str, primary: bool) -> SqlColumn {
        SqlColumn {
            name: name.into(),
            primary,
            writable: true,
            binary: false,
            unsupported: false,
        }
    }
    #[test]
    fn update_requires_keys_and_escapes_values() {
        let table = Relation {
            database: "db".into(),
            schema: Some("dbo".into()),
            name: "a]b".into(),
        };
        let sql = copy_row_sql(
            Engine::SqlServer,
            table.clone(),
            vec![col("a", true), col("b", true), col("v", false)],
            vec![Some("中'文".into()), Some("7".into()), None],
            "UPDATE".into(),
        )
        .unwrap();
        assert_eq!(
            sql,
            "UPDATE [db].[dbo].[a]]b] SET [v] = NULL WHERE [a] = N'中''文' AND [b] = N'7';"
        );
        assert!(copy_row_sql(
            Engine::SqlServer,
            table,
            vec![col("x", false)],
            vec![None],
            "UPDATE".into()
        )
        .is_err());
    }
    #[test]
    fn literals_respect_dialect_and_binary_metadata() {
        let mut c = col("x", false);
        assert_eq!(
            c.literal(Engine::Mysql, Some("O'Brien")).unwrap(),
            "'O''Brien'"
        );
        assert_eq!(
            c.literal(Engine::Postgres, Some("a\\b")).unwrap(),
            "E'a\\\\b'"
        );
        c.binary = true;
        assert_eq!(c.literal(Engine::Mysql, Some("0xAB")).unwrap(), "X'AB'");
    }
}
