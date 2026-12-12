use crate::{
    dataset::{database_error, ident, required, Column, Relation, TextRow},
    driver::Driver,
    model::{Engine, Result},
};
use serde::Serialize;

#[derive(Serialize)]
pub struct TableInfo {
    name: String,
    rows: Option<String>,
    bytes: Option<String>,
    comment: Option<String>,
    created: Option<String>,
}

pub async fn table_info(
    driver: &mut Driver,
    engine: Engine,
    namespace: &str,
) -> Result<Vec<TableInfo>> {
    let sql = match engine {
        Engine::Mysql => "SELECT TABLE_NAME, CAST(TABLE_ROWS AS CHAR),
            CAST(DATA_LENGTH + INDEX_LENGTH AS CHAR), TABLE_COMMENT, CAST(CREATE_TIME AS CHAR)
            FROM information_schema.TABLES WHERE BINARY TABLE_SCHEMA = BINARY ?
            AND TABLE_TYPE = 'BASE TABLE'",
        Engine::Postgres => "SELECT c.relname::text,
            CASE WHEN c.reltuples >= 0 THEN c.reltuples::bigint::text END,
            CASE WHEN c.relkind = 'r' THEN pg_total_relation_size(c.oid)::text END,
            obj_description(c.oid, 'pg_class'), NULL::text
            FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
            WHERE n.nspname = $1 AND c.relkind IN ('r','p')
            AND (has_table_privilege(c.oid, 'SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER')
                OR has_any_column_privilege(c.oid, 'SELECT,INSERT,UPDATE,REFERENCES'))",
        Engine::SqlServer => "SELECT t.name, CONVERT(nvarchar(32), p.row_count),
            CONVERT(nvarchar(32), a.pages * 8192), TRY_CONVERT(nvarchar(max), e.value),
            CONVERT(nvarchar(19), t.create_date, 120)
            FROM sys.tables t JOIN sys.schemas s ON t.schema_id = s.schema_id
            OUTER APPLY (SELECT SUM(rows) row_count FROM sys.partitions
                WHERE object_id = t.object_id AND index_id IN (0,1)) p
            OUTER APPLY (SELECT SUM(u.used_pages) pages FROM sys.partitions part
                JOIN sys.allocation_units u ON u.container_id =
                CASE WHEN u.type = 2 THEN part.partition_id ELSE part.hobt_id END
                WHERE part.object_id = t.object_id AND u.type IN (1,2,3)) a
            LEFT JOIN sys.extended_properties e ON e.class = 1 AND e.major_id = t.object_id
                AND e.minor_id = 0 AND e.name = N'MS_Description'
            WHERE s.name = @P1 AND t.is_ms_shipped = 0",
    };
    driver
        .text_rows(sql, &[namespace])
        .await?
        .iter()
        .map(|row| {
            Ok(TableInfo {
                name: required(row, 0)?.into(),
                rows: nullable(row, 1).map(str::to_owned),
                bytes: nullable(row, 2).map(str::to_owned),
                comment: nullable(row, 3).map(str::to_owned),
                created: nullable(row, 4).map(str::to_owned),
            })
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexColumn {
    name: String,
    method: String,
    unique: bool,
    primary: bool,
    column: Option<String>,
    included: bool,
}

pub async fn indexes(
    driver: &mut Driver,
    engine: Engine,
    table: &Relation,
) -> Result<Vec<IndexColumn>> {
    let namespace = table.schema.as_deref().unwrap_or(&table.database);
    let sql = match engine {
        Engine::Mysql => {
            "SELECT CONVERT(INDEX_NAME USING utf8mb4) COLLATE utf8mb4_general_ci,
            INDEX_TYPE, IF(NON_UNIQUE = 0, '1', '0'),
            IF(INDEX_NAME = 'PRIMARY', '1', '0'),
            CONVERT(CONCAT(COLUMN_NAME, IF(SUB_PART IS NULL, '', CONCAT('(', SUB_PART, ')')),
                   IF(COLLATION = 'D', ' DESC', '')) USING utf8mb4) COLLATE utf8mb4_general_ci, '0'
            FROM information_schema.STATISTICS
            WHERE BINARY TABLE_SCHEMA = BINARY ? AND BINARY TABLE_NAME = BINARY ?
            ORDER BY INDEX_NAME, SEQ_IN_INDEX"
        }
        Engine::Postgres => {
            "SELECT ix.relname::text, m.amname::text,
            CASE WHEN i.indisunique THEN '1' ELSE '0' END,
            CASE WHEN i.indisprimary THEN '1' ELSE '0' END,
            pg_get_indexdef(ix.oid, k.pos, true),
            CASE WHEN k.pos > i.indnkeyatts THEN '1' ELSE '0' END
            FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class t ON t.oid = i.indrelid
            JOIN pg_catalog.pg_namespace n ON n.oid = t.relnamespace
            JOIN pg_catalog.pg_class ix ON ix.oid = i.indexrelid
            JOIN pg_catalog.pg_am m ON m.oid = ix.relam
            CROSS JOIN LATERAL generate_series(1, i.indnatts) AS k(pos)
            WHERE n.nspname = $1 AND t.relname = $2 AND i.indisvalid
            ORDER BY ix.relname, k.pos"
        }
        Engine::SqlServer => {
            "SELECT i.name, i.type_desc,
            CONVERT(nvarchar(1), i.is_unique), CONVERT(nvarchar(1), i.is_primary_key),
            c.name + CASE WHEN k.is_descending_key = 1 THEN N' DESC' ELSE N'' END,
            CONVERT(nvarchar(1), k.is_included_column)
            FROM sys.tables t JOIN sys.schemas s ON s.schema_id = t.schema_id
            JOIN sys.indexes i ON i.object_id = t.object_id
            JOIN sys.index_columns k ON k.object_id = i.object_id AND k.index_id = i.index_id
            LEFT JOIN sys.columns c ON c.object_id = k.object_id AND c.column_id = k.column_id
            WHERE s.name = @P1 AND t.name = @P2 AND i.type IN (1, 2)
              AND i.is_hypothetical = 0 AND i.is_disabled = 0
              AND (k.key_ordinal > 0 OR k.is_included_column = 1)
            ORDER BY i.index_id, k.is_included_column, k.key_ordinal, k.index_column_id"
        }
    };
    driver
        .text_rows(sql, &[namespace, &table.name])
        .await?
        .iter()
        .map(|row| {
            Ok(IndexColumn {
                name: required(row, 0)?.into(),
                method: required(row, 1)?.into(),
                unique: required(row, 2)? == "1",
                primary: required(row, 3)? == "1",
                column: nullable(row, 4).map(str::to_owned),
                included: required(row, 5)? == "1",
            })
        })
        .collect()
}

pub async fn view_definition(
    driver: &mut Driver,
    engine: Engine,
    view: &Relation,
) -> Result<String> {
    let namespace = view.schema.as_deref().unwrap_or(&view.database);
    let sql = match engine {
        Engine::Mysql => "SELECT CONVERT(VIEW_DEFINITION USING utf8mb4) COLLATE utf8mb4_general_ci
            FROM information_schema.VIEWS WHERE BINARY TABLE_SCHEMA = BINARY ? AND BINARY TABLE_NAME = BINARY ?",
        Engine::Postgres => "SELECT pg_get_viewdef(c.oid, true)
            FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
            WHERE n.nspname = $1 AND c.relname = $2 AND c.relkind IN ('v', 'm')",
        Engine::SqlServer => "SELECT m.definition FROM sys.views v
            JOIN sys.schemas s ON s.schema_id = v.schema_id
            JOIN sys.sql_modules m ON m.object_id = v.object_id
            WHERE s.name = @P1 AND v.name = @P2",
    };
    let rows = driver.text_rows(sql, &[namespace, &view.name]).await?;
    rows.first()
        .and_then(|row| nullable(row, 0))
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| database_error("视图不存在，或当前账号无法查看定义"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryObject {
    pub schema: Option<String>,
    pub name: String,
    pub view: bool,
    priority: u16,
}

pub async fn query_objects(
    driver: &mut Driver,
    engine: Engine,
    database: &str,
) -> Result<Vec<QueryObject>> {
    let (sql, parameters): (&str, &[&str]) = match engine {
        Engine::Mysql => (
            "SELECT NULL, CONVERT(TABLE_NAME USING utf8mb4) COLLATE utf8mb4_general_ci,
                    CASE WHEN TABLE_TYPE = 'VIEW' THEN '1' ELSE '0' END, '1'
             FROM information_schema.TABLES
             WHERE BINARY TABLE_SCHEMA = BINARY ? AND TABLE_TYPE IN ('BASE TABLE','VIEW')
             ORDER BY TABLE_NAME",
            &[database],
        ),
        Engine::Postgres => (
            "SELECT n.nspname::text, c.relname::text,
                    CASE WHEN c.relkind IN ('v','m') THEN '1' ELSE '0' END,
                    COALESCE(array_position(current_schemas(true), n.nspname), 0)::text
             FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             WHERE c.relkind IN ('r','p','f','v','m')
               AND n.nspname NOT IN ('pg_catalog','information_schema')
               AND n.nspname !~ '^pg_(temp|toast)'
               AND pg_catalog.has_schema_privilege(n.oid, 'USAGE')
               AND (pg_catalog.has_table_privilege(c.oid, 'SELECT, INSERT, UPDATE, DELETE, REFERENCES, TRIGGER')
                    OR pg_catalog.has_any_column_privilege(c.oid, 'SELECT, INSERT, UPDATE, REFERENCES'))
             ORDER BY n.nspname, c.relname",
            &[],
        ),
        Engine::SqlServer => (
            "SELECT s.name, o.name, CASE WHEN o.type = 'V' THEN N'1' ELSE N'0' END,
                    CASE WHEN s.name = SCHEMA_NAME() THEN N'1' WHEN s.name = N'dbo' THEN N'2' ELSE N'0' END
             FROM sys.objects o JOIN sys.schemas s ON o.schema_id = s.schema_id
             WHERE o.type IN ('U','V') AND o.is_ms_shipped = 0 ORDER BY s.name, o.name",
            &[],
        ),
    };
    driver
        .text_rows(sql, parameters)
        .await?
        .iter()
        .map(|row| {
            Ok(QueryObject {
                schema: row[0].clone(),
                name: required(row, 1)?.into(),
                view: required(row, 2)? == "1",
                priority: required(row, 3)?.parse().unwrap_or_default(),
            })
        })
        .collect()
}

pub async fn query_columns(
    driver: &mut Driver,
    engine: Engine,
    table: &Relation,
) -> Result<Vec<String>> {
    let namespace = table.schema.as_deref().unwrap_or(&table.database);
    let sql = match engine {
        Engine::Mysql => "SELECT CONVERT(COLUMN_NAME USING utf8mb4) COLLATE utf8mb4_general_ci
             FROM information_schema.COLUMNS WHERE BINARY TABLE_SCHEMA = BINARY ? AND BINARY TABLE_NAME = BINARY ?
             ORDER BY ORDINAL_POSITION",
        Engine::Postgres => "SELECT a.attname::text
             FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             JOIN pg_catalog.pg_attribute a ON a.attrelid = c.oid
             WHERE n.nspname = $1 AND c.relname = $2 AND c.relkind IN ('r','p','f','v','m')
               AND a.attnum > 0 AND NOT a.attisdropped
               AND pg_catalog.has_schema_privilege(n.oid, 'USAGE')
               AND pg_catalog.has_column_privilege(c.oid, a.attnum, 'SELECT, INSERT, UPDATE, REFERENCES')
             ORDER BY a.attnum",
        Engine::SqlServer => "SELECT c.name FROM sys.objects o JOIN sys.schemas s ON o.schema_id = s.schema_id
             JOIN sys.columns c ON c.object_id = o.object_id
             WHERE s.name = @P1 AND o.name = @P2 AND o.type IN ('U','V') AND c.is_hidden = 0 ORDER BY c.column_id",
    };
    driver
        .text_rows(sql, &[namespace, &table.name])
        .await?
        .iter()
        .map(|row| Ok(required(row, 0)?.into()))
        .collect()
}

const MYSQL_COLUMNS: &str = "
SELECT CONVERT(c.COLUMN_NAME USING utf8mb4) COLLATE utf8mb4_general_ci,
       CONVERT(c.DATA_TYPE USING utf8mb4) COLLATE utf8mb4_general_ci,
       CAST(k.ORDINAL_POSITION AS CHAR CHARACTER SET utf8mb4) COLLATE utf8mb4_general_ci,
       CASE WHEN c.GENERATION_EXPRESSION <> '' THEN '1' ELSE '0' END,
       CONVERT(CONCAT(c.COLUMN_TYPE, IF(c.IS_NULLABLE = 'NO', ' NOT NULL', ''),
         IF(c.COLUMN_DEFAULT IS NULL, '', CONCAT(' DEFAULT ', c.COLUMN_DEFAULT)),
         IF(c.EXTRA = '', '', CONCAT(' ', c.EXTRA)),
         IF(c.GENERATION_EXPRESSION = '', '', CONCAT(' AS (', c.GENERATION_EXPRESSION, ')')))
         USING utf8mb4) COLLATE utf8mb4_general_ci,
       CASE WHEN c.EXTRA LIKE '%auto_increment%' THEN '1' ELSE '0' END,
       CONVERT(c.COLUMN_TYPE USING utf8mb4) COLLATE utf8mb4_general_ci, c.IS_NULLABLE,
       CONVERT(c.COLUMN_DEFAULT USING utf8mb4) COLLATE utf8mb4_general_ci,
       CONVERT(c.COLUMN_COMMENT USING utf8mb4) COLLATE utf8mb4_general_ci
FROM information_schema.COLUMNS c
JOIN information_schema.TABLES t ON t.TABLE_SCHEMA = c.TABLE_SCHEMA AND t.TABLE_NAME = c.TABLE_NAME
LEFT JOIN information_schema.KEY_COLUMN_USAGE k
  ON k.TABLE_SCHEMA = c.TABLE_SCHEMA AND k.TABLE_NAME = c.TABLE_NAME
  AND k.COLUMN_NAME = c.COLUMN_NAME AND k.CONSTRAINT_NAME = 'PRIMARY'
WHERE BINARY c.TABLE_SCHEMA = BINARY ? AND BINARY c.TABLE_NAME = BINARY ? AND t.TABLE_TYPE = 'BASE TABLE'
ORDER BY c.ORDINAL_POSITION";

const POSTGRES_COLUMNS: &str = "
SELECT a.attname::text, t.typname::text, format_type(a.atttypid, a.atttypmod),
       (SELECT key.ordinal::text FROM unnest(i.indkey) WITH ORDINALITY AS key(attnum, ordinal)
        WHERE key.attnum = a.attnum AND key.ordinal <= i.indnkeyatts), a.attnotnull::text,
       pg_get_expr(d.adbin, d.adrelid), a.attgenerated::text, a.attidentity::text,
       tn.nspname::text, CASE WHEN a.attcollation <> t.typcollation THEN
           quote_ident(cn.nspname) || '.' || quote_ident(cl.collname) END,
       col_description(c.oid, a.attnum)
FROM pg_catalog.pg_class c
JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
JOIN pg_catalog.pg_attribute a ON a.attrelid = c.oid
JOIN pg_catalog.pg_type t ON t.oid = a.atttypid
JOIN pg_catalog.pg_namespace tn ON tn.oid = t.typnamespace
LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid = c.oid AND d.adnum = a.attnum
LEFT JOIN pg_catalog.pg_index i ON i.indrelid = c.oid AND i.indisprimary
LEFT JOIN pg_catalog.pg_collation cl ON cl.oid = a.attcollation
LEFT JOIN pg_catalog.pg_namespace cn ON cn.oid = cl.collnamespace
WHERE n.nspname = $1 AND c.relname = $2 AND c.relkind IN ('r', 'p', 'f')
  AND a.attnum > 0 AND NOT a.attisdropped
ORDER BY a.attnum";

const SQL_SERVER_COLUMNS: &str = "
SELECT c.name, ty.name, CONVERT(nvarchar(12), c.max_length),
       CONVERT(nvarchar(4), c.precision), CONVERT(nvarchar(4), c.scale),
       CONVERT(nvarchar(12), k.key_ordinal), CONVERT(nvarchar(1), c.is_nullable),
       dc.definition, cc.definition, CONVERT(nvarchar(1), cc.is_persisted),
       CONVERT(nvarchar(100), ic.seed_value), CONVERT(nvarchar(100), ic.increment_value),
       c.collation_name,
       CASE WHEN ty.is_user_defined = 1 OR c.xml_collection_id <> 0 OR c.is_filestream = 1
               OR c.is_sparse = 1 OR c.encryption_type IS NOT NULL THEN N'1' ELSE N'0' END,
       CONVERT(nvarchar(4000), ep.value)
FROM sys.tables t
JOIN sys.schemas s ON s.schema_id = t.schema_id
JOIN sys.columns c ON c.object_id = t.object_id
JOIN sys.types ty ON ty.user_type_id = c.user_type_id
LEFT JOIN sys.default_constraints dc ON dc.object_id = c.default_object_id
LEFT JOIN sys.computed_columns cc ON cc.object_id = c.object_id AND cc.column_id = c.column_id
LEFT JOIN sys.identity_columns ic ON ic.object_id = c.object_id AND ic.column_id = c.column_id
LEFT JOIN sys.indexes i ON i.object_id = c.object_id AND i.is_primary_key = 1
LEFT JOIN sys.index_columns k ON k.object_id = i.object_id AND k.index_id = i.index_id AND k.column_id = c.column_id AND k.key_ordinal > 0
LEFT JOIN sys.extended_properties ep ON ep.class = 1 AND ep.major_id = c.object_id
  AND ep.minor_id = c.column_id AND ep.name = N'MS_Description'
WHERE s.name = @P1 AND t.name = @P2 AND c.is_hidden = 0
ORDER BY c.column_id";

pub async fn columns(driver: &mut Driver, engine: Engine, table: &Relation) -> Result<Vec<Column>> {
    let namespace = table.schema.as_deref().unwrap_or(&table.database);
    let query = match engine {
        Engine::Mysql => MYSQL_COLUMNS,
        Engine::Postgres => POSTGRES_COLUMNS,
        Engine::SqlServer => SQL_SERVER_COLUMNS,
    };
    let rows = driver.text_rows(query, &[namespace, &table.name]).await?;
    if rows.is_empty() {
        return Err(database_error(
            "表不存在、没有可见字段或当前账号无法读取表定义",
        ));
    }
    rows.into_iter()
        .map(|row| match engine {
            Engine::Mysql => mysql_column(row),
            Engine::Postgres => postgres_column(row),
            Engine::SqlServer => sql_server_column(row),
        })
        .collect()
}

fn nullable(row: &TextRow, index: usize) -> Option<&str> {
    row.get(index).and_then(Option::as_deref)
}

fn primary(row: &TextRow, index: usize) -> Option<i32> {
    nullable(row, index).and_then(|value| value.parse().ok())
}

fn mysql_column(row: TextRow) -> Result<Column> {
    let native_type = required(&row, 1)?;
    Ok(Column {
        data_type: required(&row, 6)?.into(),
        nullable: required(&row, 7)? == "YES",
        default_value: nullable(&row, 8).map(str::to_owned),
        comment: nullable(&row, 9)
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        name: required(&row, 0)?.into(),
        native_type: native_type.into(),
        definition: format!(
            "{} {}",
            ident(Engine::Mysql, required(&row, 0)?),
            required(&row, 4)?
        ),
        primary: primary(&row, 2),
        generated: required(&row, 3)? == "1",
        identity: required(&row, 5)? == "1",
        unsupported: matches!(
            native_type,
            "geometry"
                | "point"
                | "linestring"
                | "polygon"
                | "multipoint"
                | "multilinestring"
                | "multipolygon"
                | "geometrycollection"
                | "vector"
        ),
    })
}

fn postgres_column(row: TextRow) -> Result<Column> {
    let name = required(&row, 0)?;
    let native_type = required(&row, 1)?;
    let mut definition = format!("{} {}", ident(Engine::Postgres, name), required(&row, 2)?);
    if let Some(collation) = nullable(&row, 9) {
        definition.push_str(&format!(" COLLATE {collation}"));
    }
    let generated = required(&row, 6)? == "s";
    let identity = required(&row, 7)?;
    if !identity.is_empty() {
        let mode = if identity == "a" {
            "ALWAYS"
        } else {
            "BY DEFAULT"
        };
        definition.push_str(&format!(" GENERATED {mode} AS IDENTITY"));
    } else if let Some(default) = nullable(&row, 5) {
        if generated {
            definition.push_str(&format!(" GENERATED ALWAYS AS ({default}) STORED"));
        } else {
            definition.push_str(&format!(" DEFAULT {default}"));
        }
    }
    if required(&row, 4)? == "true" {
        definition.push_str(" NOT NULL");
    }
    Ok(Column {
        data_type: required(&row, 2)?.into(),
        nullable: required(&row, 4)? != "true",
        default_value: nullable(&row, 5)
            .filter(|_| !generated && identity.is_empty())
            .map(str::to_owned),
        comment: nullable(&row, 10).map(str::to_owned),
        name: name.into(),
        native_type: native_type.into(),
        definition,
        primary: primary(&row, 3),
        generated,
        identity: !identity.is_empty(),
        unsupported: required(&row, 8)? != "pg_catalog" || required(&row, 6)? == "v",
    })
}

fn sql_server_column(row: TextRow) -> Result<Column> {
    let name = required(&row, 0)?;
    let native_type = required(&row, 1)?;
    let mut definition = ident(Engine::SqlServer, name);
    let generated;
    let data_type;
    let mut identity = false;
    if let Some(expression) = nullable(&row, 8) {
        data_type = native_type.into();
        definition.push_str(&format!(" AS {expression}"));
        if nullable(&row, 9) == Some("1") {
            definition.push_str(" PERSISTED");
        }
        generated = true;
    } else {
        let type_declaration = match native_type {
            "nchar" | "nvarchar" | "char" | "varchar" | "binary" | "varbinary" => {
                let length: i32 = required(&row, 2)?
                    .parse()
                    .map_err(|_| database_error("字段长度无效"))?;
                let value = if length == -1 {
                    "max".into()
                } else if matches!(native_type, "nchar" | "nvarchar") {
                    (length / 2).to_string()
                } else {
                    length.to_string()
                };
                format!("{native_type}({value})")
            }
            "decimal" | "numeric" => format!(
                "{native_type}({}, {})",
                required(&row, 3)?,
                required(&row, 4)?
            ),
            "datetime2" | "datetimeoffset" | "time" => {
                format!("{native_type}({})", required(&row, 4)?)
            }
            "float" => format!("float({})", required(&row, 3)?),
            "timestamp" => "rowversion".into(),
            _ => native_type.into(),
        };
        definition.push(' ');
        definition.push_str(&type_declaration);
        data_type = type_declaration;
        if let Some(collation) = nullable(&row, 12) {
            definition.push_str(&format!(" COLLATE {collation}"));
        }
        if let (Some(seed), Some(increment)) = (nullable(&row, 10), nullable(&row, 11)) {
            definition.push_str(&format!(" IDENTITY({seed}, {increment})"));
            identity = true;
        }
        if let Some(default) = nullable(&row, 7) {
            definition.push_str(&format!(" DEFAULT {default}"));
        }
        definition.push_str(if required(&row, 6)? == "1" {
            " NULL"
        } else {
            " NOT NULL"
        });
        generated = matches!(native_type, "timestamp" | "rowversion");
    }
    Ok(Column {
        data_type,
        nullable: required(&row, 6)? == "1",
        default_value: nullable(&row, 7).map(str::to_owned),
        comment: nullable(&row, 14).map(str::to_owned),
        name: name.into(),
        native_type: native_type.into(),
        definition,
        primary: primary(&row, 5),
        generated,
        identity,
        unsupported: required(&row, 13)? == "1"
            || matches!(
                native_type,
                "geography" | "geometry" | "sql_variant" | "hierarchyid" | "vector"
            ),
    })
}
