use futures_util::TryStreamExt;
use serde::{Deserialize, Serialize};
use sqlx::{Executor, Row};

use crate::{
    driver::{sqlx_error, tds_error, Driver},
    model::{AppError, Engine, ErrorKind, Result},
};

pub const PAGE_SIZES: [u16; 3] = [100, 500, 1000];
const PREVIEW_CHARS: usize = 1024;

pub type TextRow = Vec<Option<String>>;

#[derive(Clone, Debug, Deserialize)]
pub struct Relation {
    pub database: String,
    pub schema: Option<String>,
    pub name: String,
}

impl Relation {
    pub fn validate(&self, engine: Engine) -> Result<()> {
        validate_name(&self.database)?;
        validate_name(&self.name)?;
        match (engine, self.schema.as_deref()) {
            (Engine::Mysql, None) => Ok(()),
            (Engine::Mysql, Some(_)) | (_, None) => Err(invalid("表的架构无效")),
            (_, Some(schema)) => validate_name(schema),
        }
    }

    pub fn qualified(&self, engine: Engine) -> String {
        let namespace = self.schema.as_deref().unwrap_or(&self.database);
        format!("{}.{}", ident(engine, namespace), ident(engine, &self.name))
    }
}

pub fn validate_name(name: &str) -> Result<()> {
    if name.is_empty() || name.contains('\0') {
        return Err(invalid("数据库对象名称无效"));
    }
    Ok(())
}

pub fn ident(engine: Engine, name: &str) -> String {
    match engine {
        Engine::Mysql => format!("\x60{}\x60", name.replace('\x60', "\x60\x60")),
        Engine::Postgres => format!("\"{}\"", name.replace('"', "\"\"")),
        Engine::SqlServer => format!("[{}]", name.replace(']', "]]")),
    }
}

pub fn invalid(message: impl Into<String>) -> AppError {
    AppError::new(ErrorKind::Validation, message)
}

pub fn database_error(message: impl Into<String>) -> AppError {
    AppError::new(ErrorKind::Database, message)
}

pub fn required(row: &TextRow, index: usize) -> Result<&str> {
    row.get(index)
        .and_then(Option::as_deref)
        .ok_or_else(|| database_error("数据库返回了不完整的表定义"))
}

impl Driver {
    pub async fn visit_text(
        &mut self,
        query: &str,
        parameters: &[&str],
        mut visit: impl FnMut(TextRow) -> Result<()> + Send,
    ) -> Result<()> {
        self.visit_async(query, parameters, |row| std::future::ready(visit(row)))
            .await
    }

    pub async fn visit_async<F: std::future::Future<Output = Result<()>> + Send>(
        &mut self,
        query: &str,
        parameters: &[&str],
        mut visit: impl FnMut(TextRow) -> F + Send,
    ) -> Result<()> {
        match self {
            Self::Mysql(connection) => {
                let mut statement = sqlx::query(query);
                for parameter in parameters {
                    statement = statement.bind(parameter);
                }
                let mut rows = statement.fetch(connection);
                while let Some(row) = rows.try_next().await.map_err(sqlx_error)? {
                    let values = (0..row.len())
                        .map(|index| row.try_get_unchecked(index).map_err(sqlx_error))
                        .collect::<Result<_>>()?;
                    visit(values).await?;
                }
            }
            Self::Postgres(connection) => {
                let mut statement = sqlx::query(query);
                for parameter in parameters {
                    statement = statement.bind(parameter);
                }
                let mut rows = statement.fetch(connection);
                while let Some(row) = rows.try_next().await.map_err(sqlx_error)? {
                    let values = (0..row.len())
                        .map(|index| row.try_get(index).map_err(sqlx_error))
                        .collect::<Result<_>>()?;
                    visit(values).await?;
                }
            }
            Self::SqlServer(connection) => {
                let params: Vec<&dyn tiberius::ToSql> = parameters
                    .iter()
                    .map(|param| param as &dyn tiberius::ToSql)
                    .collect();
                let mut rows = connection
                    .query(query, &params)
                    .await
                    .map_err(tds_error)?
                    .into_row_stream();
                while let Some(row) = rows.try_next().await.map_err(tds_error)? {
                    let values = (0..row.len())
                        .map(|index| {
                            row.try_get::<&str, _>(index)
                                .map(|value| value.map(str::to_owned))
                                .map_err(tds_error)
                        })
                        .collect::<Result<_>>()?;
                    visit(values).await?;
                }
            }
        }
        Ok(())
    }

    pub async fn text_rows(&mut self, query: &str, parameters: &[&str]) -> Result<Vec<TextRow>> {
        let mut rows = Vec::new();
        self.visit_text(query, parameters, |row| {
            rows.push(row);
            Ok(())
        })
        .await?;
        Ok(rows)
    }

    pub async fn execute_fixed(&mut self, sql: &str) -> Result<()> {
        match self {
            Self::Mysql(conn) => {
                conn.execute(sql).await.map_err(sqlx_error)?;
            }
            Self::Postgres(conn) => {
                sqlx::query(sql).execute(conn).await.map_err(sqlx_error)?;
            }
            Self::SqlServer(conn) => {
                conn.simple_query(sql)
                    .await
                    .map_err(tds_error)?
                    .into_results()
                    .await
                    .map_err(tds_error)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Column {
    pub data_type: String,
    pub nullable: bool,
    pub default_value: Option<String>,
    pub comment: Option<String>,
    pub name: String,
    pub native_type: String,
    pub definition: String,
    pub primary: Option<i32>,
    pub generated: bool,
    pub identity: bool,
    pub unsupported: bool,
}

impl Column {
    pub fn binary(&self, engine: Engine) -> bool {
        match engine {
            Engine::Mysql => matches!(
                self.native_type.as_str(),
                "binary" | "varbinary" | "tinyblob" | "blob" | "mediumblob" | "longblob" | "bit"
            ),
            Engine::SqlServer => matches!(
                self.native_type.as_str(),
                "binary" | "varbinary" | "image" | "timestamp" | "rowversion"
            ),
            Engine::Postgres => self.native_type == "bytea",
        }
    }

    pub fn projection(&self, engine: Engine, preview: bool) -> String {
        let name = ident(engine, &self.name);
        let value = match engine {
            Engine::Mysql if self.binary(engine) => format!(
                "CAST(HEX({name}) AS CHAR CHARACTER SET utf8mb4) COLLATE utf8mb4_general_ci"
            ),
            Engine::Mysql
                if matches!(
                    self.native_type.as_str(),
                    "geometry"
                        | "point"
                        | "linestring"
                        | "polygon"
                        | "multipoint"
                        | "multilinestring"
                        | "multipolygon"
                        | "geometrycollection"
                ) =>
            {
                format!("CONVERT(ST_AsText({name}) USING utf8mb4) COLLATE utf8mb4_general_ci")
            }
            Engine::Mysql => {
                format!("CAST({name} AS CHAR CHARACTER SET utf8mb4) COLLATE utf8mb4_general_ci")
            }
            Engine::Postgres => format!("{name}::text"),
            Engine::SqlServer if self.binary(engine) => {
                format!("CONVERT(nvarchar(max), CONVERT(varchar(max), {name}, 2))")
            }
            Engine::SqlServer
                if matches!(
                    self.native_type.as_str(),
                    "geography" | "geometry" | "hierarchyid"
                ) =>
            {
                format!("CONVERT(nvarchar(max), {name}.ToString())")
            }
            Engine::SqlServer
                if matches!(
                    self.native_type.as_str(),
                    "datetime" | "datetime2" | "smalldatetime" | "datetimeoffset" | "time" | "date"
                ) =>
            {
                format!("CONVERT(nvarchar(max), {name}, 126)")
            }
            Engine::SqlServer if matches!(self.native_type.as_str(), "float" | "real") => {
                format!("CONVERT(nvarchar(max), {name}, 3)")
            }
            Engine::SqlServer if matches!(self.native_type.as_str(), "money" | "smallmoney") => {
                format!("CONVERT(nvarchar(max), {name}, 2)")
            }
            Engine::SqlServer => format!("CONVERT(nvarchar(max), {name})"),
        };
        if preview {
            format!("LEFT({value}, {})", PREVIEW_CHARS + 1)
        } else {
            value
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TablePage {
    pub field_types: Vec<String>,
    pub sql_columns: Vec<crate::row_sql::SqlColumn>,
    pub engine: Engine,
    pub columns: Vec<String>,
    pub rows: Vec<TextRow>,
    pub has_next: bool,
    pub stable_order: bool,
    pub shortened: bool,
    pub row_keys: Vec<Option<Vec<String>>>,
    pub key_columns: Vec<String>,
    pub editable_columns: Vec<String>,
    pub truncated: std::collections::BTreeMap<usize, Vec<usize>>,
    pub insertable: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    name: String,
    definition: String,
    primary: Option<i32>,
    data_type: String,
    nullable: bool,
    default_value: Option<String>,
    comment: Option<String>,
    identity: bool,
    generated: bool,
    unsupported: bool,
}

pub async fn read_structure(
    driver: &mut Driver,
    engine: Engine,
    table: &Relation,
) -> Result<Vec<Field>> {
    Ok(super::metadata::columns(driver, engine, table)
        .await?
        .into_iter()
        .map(|column| Field {
            name: column.name,
            definition: column.definition,
            primary: column.primary,
            data_type: column.data_type,
            nullable: column.nullable,
            default_value: column.default_value,
            comment: column.comment,
            identity: column.identity,
            generated: column.generated,
            unsupported: column.unsupported,
        })
        .collect())
}

pub fn primary_indexes(columns: &[Column]) -> Vec<usize> {
    let mut keys = columns
        .iter()
        .enumerate()
        .filter_map(|(index, column)| column.primary.map(|position| (position, index)))
        .collect::<Vec<_>>();
    keys.sort_unstable();
    keys.into_iter().map(|(_, index)| index).collect()
}

fn supports_delete_key(column: &Column) -> bool {
    !column.unsupported
        && !matches!(
            column.native_type.as_str(),
            "float"
                | "double"
                | "real"
                | "float4"
                | "float8"
                | "timestamp"
                | "timestamptz"
                | "datetimeoffset"
        )
}

pub async fn writes_are_transactional(
    driver: &mut Driver,
    engine: Engine,
    table: &Relation,
) -> Result<bool> {
    let (query, namespace) = match engine {
        Engine::Mysql => (
            "SELECT '1' FROM information_schema.TABLES
             WHERE BINARY TABLE_SCHEMA = BINARY ? AND BINARY TABLE_NAME = BINARY ? AND ENGINE = 'InnoDB'",
            table.database.as_str(),
        ),
        Engine::Postgres => (
            "SELECT '1'::text FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = $1 AND c.relname = $2 AND c.relkind IN ('r', 'p')",
            table.schema.as_deref().unwrap_or_default(),
        ),
        Engine::SqlServer => return Ok(true),
    };
    let rows = driver.text_rows(query, &[namespace, &table.name]).await?;
    Ok(rows
        .first()
        .and_then(|row| row.first())
        .and_then(Option::as_deref)
        == Some("1"))
}

pub async fn delete_row(
    driver: &mut Driver,
    engine: Engine,
    table: &Relation,
    key_columns: &[String],
    key: &[String],
) -> Result<()> {
    let columns = super::metadata::columns(driver, engine, table).await?;
    let predicates = key_predicates(engine, &columns, key_columns, key, 0)?;
    if !writes_are_transactional(driver, engine, table).await? {
        return Err(invalid("此表的存储引擎不支持事务删除"));
    }
    let query = format!("DELETE FROM {} WHERE {predicates}", table.qualified(engine));
    let parameters = key
        .iter()
        .map(|value| Some(value.as_str()))
        .collect::<Vec<_>>();
    write_batch(driver, engine, &[(query, parameters)]).await
}

pub fn text_equals(engine: Engine, projection: &str, parameter: usize) -> String {
    match engine {
        Engine::Mysql => format!("BINARY ({projection}) = BINARY ?"),
        Engine::Postgres => {
            format!("({projection}) COLLATE \"C\" = ${parameter}::text COLLATE \"C\"")
        }
        Engine::SqlServer => format!(
            "CONVERT(varbinary(max), {projection}) = CONVERT(varbinary(max), @P{parameter})"
        ),
    }
}

pub fn key_predicates(
    engine: Engine,
    columns: &[Column],
    key_columns: &[String],
    key: &[String],
    offset: usize,
) -> Result<String> {
    let primary = primary_indexes(&columns);
    if primary.is_empty()
        || !primary
            .iter()
            .all(|&index| supports_delete_key(&columns[index]))
        || primary
            .iter()
            .map(|&index| &columns[index].name)
            .ne(key_columns)
        || primary.len() != key.len()
        || key
            .iter()
            .any(|value| value.chars().count() > PREVIEW_CHARS)
    {
        return Err(invalid("无法用完整主键定位这条记录"));
    }
    Ok(primary
        .iter()
        .enumerate()
        .map(|(position, &index)| {
            text_equals(
                engine,
                &columns[index].projection(engine, false),
                offset + position + 1,
            )
        })
        .collect::<Vec<_>>()
        .join(" AND "))
}

pub type Statement<'a> = (String, Vec<Option<&'a str>>);

pub async fn write_batch(
    driver: &mut Driver,
    engine: Engine,
    statements: &[Statement<'_>],
) -> Result<()> {
    driver
        .execute_fixed(if engine == Engine::SqlServer {
            "SET XACT_ABORT ON; BEGIN TRANSACTION;"
        } else {
            "BEGIN"
        })
        .await?;
    for (query, parameters) in statements {
        let affected = execute_change(driver, query, parameters).await;
        if matches!(affected, Ok(1)) {
            continue;
        }
        let _ = driver
            .execute_fixed(if engine == Engine::SqlServer {
                "IF @@TRANCOUNT > 0 ROLLBACK TRANSACTION"
            } else {
                "ROLLBACK"
            })
            .await;
        return affected.and_then(|count| {
            Err(database_error(if count == 0 {
                "记录已变化、已删除或值未变化，请刷新后重试"
            } else {
                "操作影响了多条记录，已回滚"
            }))
        });
    }
    driver
        .execute_fixed(if engine == Engine::SqlServer {
            "COMMIT TRANSACTION"
        } else {
            "COMMIT"
        })
        .await
}

pub(crate) async fn execute_change(
    driver: &mut Driver,
    query: &str,
    parameters: &[Option<&str>],
) -> Result<u64> {
    match driver {
        Driver::Mysql(conn) => {
            let mut statement = sqlx::query(query);
            for param in parameters {
                statement = statement.bind(*param);
            }
            statement
                .execute(conn)
                .await
                .map(|result| result.rows_affected())
                .map_err(sqlx_error)
        }
        Driver::Postgres(conn) => {
            let mut statement = sqlx::query(query);
            for param in parameters {
                statement = statement.bind(*param);
            }
            statement
                .execute(conn)
                .await
                .map(|result| result.rows_affected())
                .map_err(sqlx_error)
        }
        Driver::SqlServer(connection) => {
            let params: Vec<&dyn tiberius::ToSql> = parameters
                .iter()
                .map(|param| param as &dyn tiberius::ToSql)
                .collect();
            let batch =
                format!("{query}; SELECT CONVERT(bigint, @@ROWCOUNT) AS datapilot_affected_rows;");
            async {
                let row = connection
                    .query(batch, &params)
                    .await
                    .map_err(tds_error)?
                    .into_results()
                    .await
                    .map_err(tds_error)?
                    .into_iter()
                    .last()
                    .and_then(|rows| rows.into_iter().next())
                    .ok_or_else(|| database_error("无法核对受影响行数"))?;
                row.try_get::<i64, _>("datapilot_affected_rows")
                    .map_err(tds_error)?
                    .and_then(|value| u64::try_from(value).ok())
                    .ok_or_else(|| database_error("无法核对受影响行数"))
            }
            .await
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridOptions {
    #[serde(default)]
    pub filters: Vec<GridFilter>,
    #[serde(default)]
    pub sorts: Vec<GridSort>,
    pub filter: Option<GridFilter>,
    pub sort: Option<GridSort>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridFilter {
    #[serde(default)]
    or: bool,
    column: String,
    operator: FilterOperator,
    value: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum FilterOperator {
    Contains,
    Equals,
    NotEquals,
    IsNull,
    IsNotNull,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridSort {
    column: String,
    descending: bool,
}

pub fn grid_clauses<'a>(
    engine: Engine,
    columns: &[Column],
    primary: &[usize],
    options: &'a GridOptions,
) -> Result<(String, String, Vec<&'a str>)> {
    let find = |name: &str| {
        columns
            .iter()
            .find(|column| column.name == name)
            .ok_or_else(|| invalid("筛选或排序字段已变更，请刷新后重试"))
    };
    let mut params = Vec::new();
    let mut condition = String::new();
    if options.filters.len() + usize::from(options.filter.is_some()) > 32
        || options.sorts.len() + usize::from(options.sort.is_some()) > 32
    {
        return Err(invalid("筛选和排序分别最多支持 32 项"));
    }
    for filter in options.filter.iter().chain(&options.filters) {
        let column = find(&filter.column)?;
        let quoted = ident(engine, &column.name);
        let predicate = match filter.operator {
            FilterOperator::IsNull => format!("{quoted} IS NULL"),
            FilterOperator::IsNotNull => format!("{quoted} IS NOT NULL"),
            FilterOperator::Equals | FilterOperator::NotEquals | FilterOperator::Contains => {
                if filter.value.chars().count() > 1024 {
                    return Err(invalid("筛选值最多输入 1024 个字符"));
                }
                params.push(filter.value.as_str());
                let projection = column.projection(engine, false);
                let n = params.len();
                match (&filter.operator, engine) {
                    (FilterOperator::Equals, _) => text_equals(engine, &projection, n),
                    (FilterOperator::NotEquals, _) => format!("({quoted} IS NULL OR NOT ({}))", text_equals(engine, &projection, n)),
                    (_, Engine::Mysql) => format!("LOCATE(CAST(? AS BINARY), CAST({projection} AS BINARY)) > 0"),
                    (_, Engine::Postgres) => format!("strpos({projection}, ${n}::text) > 0"),
                    (_, Engine::SqlServer) => format!("CHARINDEX(@P{n} COLLATE Latin1_General_100_BIN2, {projection} COLLATE Latin1_General_100_BIN2) > 0"),
                }
            }
        };
        condition = if condition.is_empty() {
            predicate
        } else {
            let join = if filter.or { "OR" } else { "AND" };
            format!("({condition} {join} {predicate})")
        };
    }
    let mut sort = Vec::new();
    if !condition.is_empty() {
        condition.insert_str(0, " WHERE ");
    }
    let mut ordered = std::collections::HashSet::new();
    for choice in options.sort.iter().chain(&options.sorts) {
        if !ordered.insert(&choice.column) {
            return Err(invalid("排序字段不能重复"));
        }
        let column = find(&choice.column)?;
        let direction = if choice.descending { "DESC" } else { "ASC" };
        let value = if column.unsupported
            || matches!(
                column.native_type.as_str(),
                "text" | "ntext" | "image" | "xml" | "json" | "set"
            ) {
            column.projection(engine, false)
        } else {
            ident(engine, &column.name)
        };
        sort.push(format!("{value} {direction}"));
    }
    sort.extend(primary.iter().filter_map(|&index| {
        let name = &columns[index].name;
        if ordered.contains(name) {
            return None;
        }
        Some(ident(engine, name))
    }));
    let order = if sort.is_empty() {
        String::new()
    } else {
        format!(" ORDER BY {}", sort.join(", "))
    };
    Ok((condition, order, params))
}

pub async fn read_page(
    driver: &mut Driver,
    engine: Engine,
    table: &Relation,
    page: u32,
    size: u16,
) -> Result<TablePage> {
    read_grid(driver, engine, table, page, size, &GridOptions::default()).await
}

pub async fn read_grid(
    driver: &mut Driver,
    engine: Engine,
    table: &Relation,
    page: u32,
    size: u16,
    options: &GridOptions,
) -> Result<TablePage> {
    table.validate(engine)?;
    if page == 0 || !PAGE_SIZES.contains(&size) {
        return Err(invalid("分页参数无效"));
    }
    let columns = super::metadata::columns(driver, engine, table).await?;
    let primary = primary_indexes(&columns);
    let (condition, order, parameters) = grid_clauses(engine, &columns, &primary, options)?;
    let order_sql = if order.is_empty() && engine == Engine::SqlServer {
        " ORDER BY (SELECT NULL)"
    } else {
        &order
    };
    let select = columns
        .iter()
        .map(|column| column.projection(engine, true))
        .collect::<Vec<_>>()
        .join(", ");
    let offset = u64::from(page - 1) * u64::from(size);
    let limit = size + 1;
    let window = if engine == Engine::SqlServer {
        format!("OFFSET {offset} ROWS FETCH NEXT {limit} ROWS ONLY")
    } else {
        format!("LIMIT {limit} OFFSET {offset}")
    };
    let query = format!(
        "SELECT {select} FROM {}{condition}{order_sql} {window}",
        table.qualified(engine)
    );
    let mut rows = driver.text_rows(&query, &parameters).await?;
    let has_next = rows.len() > usize::from(size);
    rows.truncate(usize::from(size));
    let transactional = writes_are_transactional(driver, engine, table).await?;
    let eligible = !primary.is_empty()
        && primary
            .iter()
            .all(|&index| supports_delete_key(&columns[index]))
        && transactional;
    let row_keys = rows
        .iter()
        .map(|row| {
            if !eligible {
                return None;
            }
            primary
                .iter()
                .map(|&index| {
                    row[index]
                        .as_ref()
                        .filter(|value| value.chars().count() <= PREVIEW_CHARS)
                        .cloned()
                })
                .collect::<Option<Vec<_>>>()
        })
        .collect();
    let mut shortened = false;
    let mut truncated = std::collections::BTreeMap::new();
    for (row_index, row) in rows.iter_mut().enumerate() {
        for (index, (column, cell)) in columns.iter().zip(row).enumerate() {
            if let Some(value) = cell {
                if let Some((offset, _)) = value.char_indices().nth(PREVIEW_CHARS) {
                    value.truncate(offset);
                    value.push('…');
                    shortened = true;
                    truncated
                        .entry(row_index)
                        .or_insert_with(Vec::new)
                        .push(index);
                }
                if engine != Engine::Postgres && column.binary(engine) {
                    value.insert_str(0, "0x");
                }
            }
        }
    }
    Ok(TablePage {
        field_types: columns
            .iter()
            .map(|column| column.data_type.clone())
            .collect(),
        engine,
        sql_columns: columns
            .iter()
            .map(|c| crate::row_sql::SqlColumn::new(c, engine))
            .collect(),
        key_columns: primary
            .iter()
            .map(|&index| columns[index].name.clone())
            .collect(),
        editable_columns: columns
            .iter()
            .filter(|column| transactional && crate::row_edit::editable(column, engine))
            .map(|column| column.name.clone())
            .collect(),
        truncated,
        insertable: transactional,
        columns: columns.into_iter().map(|column| column.name).collect(),
        rows,
        has_next,
        stable_order: !primary.is_empty(),
        shortened,
        row_keys,
    })
}

#[cfg(test)]
mod grid_tests {
    use super::*;

    fn field(name: &str) -> Column {
        Column {
            name: name.into(),
            native_type: "varchar".into(),
            data_type: "varchar".into(),
            nullable: true,
            default_value: None,
            comment: None,
            definition: String::new(),
            primary: None,
            generated: false,
            identity: false,
            unsupported: false,
        }
    }

    #[test]
    fn filters_bind_values_in_order_and_keep_primary_tiebreakers() {
        let columns = [field("id"), field("name"), field("city")];
        let options = serde_json::from_value(serde_json::json!({
            "filters": [
                {"column":"name","operator":"equals","value":"a'b"},
                {"column":"city","operator":"isNull","value":"","or":true},
                {"column":"city","operator":"contains","value":"%_"},
                {"column":"name","operator":"notEquals","value":"other"}
            ],
            "sorts": [{"column":"city","descending":true},{"column":"name","descending":false}]
        }))
        .unwrap();
        for engine in [Engine::Postgres, Engine::Mysql, Engine::SqlServer] {
            let (condition, order, args) =
                grid_clauses(engine, &columns, &[0, 1], &options).unwrap();
            assert_eq!(args, ["a'b", "%_", "other"]);
            assert!(!condition.contains("a'b"));
            assert!(condition.contains(" IS NULL) AND "));
            assert!(condition.contains("IS NULL OR NOT"));
            match engine {
                Engine::Postgres => {
                    assert!(condition.contains("$2::text") && condition.contains("$3::text"))
                }
                Engine::Mysql => assert_eq!(condition.matches('?').count(), 3),
                Engine::SqlServer => {
                    assert!(condition.contains("@P2 ") && condition.contains("@P3)"))
                }
            }
            assert_eq!(
                order,
                format!(
                    " ORDER BY {} DESC, {} ASC, {}",
                    ident(engine, "city"),
                    ident(engine, "name"),
                    ident(engine, "id")
                )
            );
        }
    }

    #[test]
    fn rejects_duplicate_sorts_and_unknown_filters() {
        let columns = [field("name")];
        for input in [
            serde_json::json!({"sorts":[{"column":"name","descending":true},{"column":"name","descending":false}]}),
            serde_json::json!({"filter":{"column":"gone","operator":"equals","value":"x"}}),
        ] {
            let options = serde_json::from_value(input).unwrap();
            assert!(grid_clauses(Engine::Mysql, &columns, &[], &options).is_err());
        }
    }
}
