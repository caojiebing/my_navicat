use crate::{
    dataset::{ident, invalid, validate_name, Relation, TextRow},
    driver::Driver,
    model::{Engine, Result},
};
use serde::Deserialize;

pub async fn inspect(
    driver: &mut Driver,
    engine: Engine,
    table: &Relation,
    kind: &str,
) -> Result<Vec<TextRow>> {
    let ns = table.schema.as_ref().unwrap_or(&table.database);
    let sql = match kind {
        "PROCEDURE" | "FUNCTION" if engine == Engine::Mysql => {
            let statement = format!("SHOW CREATE {kind} {}", table.qualified(engine));
            return driver.text_rows(&statement, &[]).await;
        }
        "columns" => match engine {
            Engine::Mysql => "SELECT '',c.TABLE_NAME,c.COLUMN_NAME,c.COLUMN_TYPE,c.IS_NULLABLE,c.COLUMN_DEFAULT,c.EXTRA
              FROM information_schema.COLUMNS c JOIN information_schema.TABLES t USING(TABLE_SCHEMA,TABLE_NAME)
              WHERE c.TABLE_SCHEMA=DATABASE() AND t.TABLE_TYPE='BASE TABLE' ORDER BY c.TABLE_NAME,c.ORDINAL_POSITION",
            Engine::Postgres => "SELECT n.nspname::text,t.relname::text,a.attname::text,format_type(a.atttypid,a.atttypmod),
              CASE WHEN a.attnotnull THEN 'NO' ELSE 'YES' END,pg_get_expr(d.adbin,d.adrelid),concat(a.attidentity,a.attgenerated)
              FROM pg_class t JOIN pg_namespace n ON n.oid=t.relnamespace JOIN pg_attribute a ON a.attrelid=t.oid
              LEFT JOIN pg_attrdef d ON d.adrelid=t.oid AND d.adnum=a.attnum
              WHERE t.relkind IN ('r','p') AND NOT t.relispartition AND a.attnum>0 AND NOT a.attisdropped
              AND n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname !~ '^pg_' AND has_column_privilege(t.oid,a.attnum,'SELECT')
              ORDER BY 1,2,a.attnum",
            Engine::SqlServer => "SELECT SCHEMA_NAME(t.schema_id),t.name,c.name,CONCAT(TYPE_NAME(c.user_type_id),
              CASE WHEN TYPE_NAME(c.user_type_id) IN ('varchar','nvarchar','char','nchar','varbinary','binary')
              THEN CONCAT('(',CASE WHEN c.max_length=-1 THEN 'max' ELSE CONVERT(varchar, c.max_length / CASE WHEN TYPE_NAME(c.user_type_id) IN ('nvarchar','nchar') THEN 2 ELSE 1 END) END,')')
              WHEN TYPE_NAME(c.user_type_id) IN ('numeric','decimal') THEN CONCAT('(',c.precision,',',c.scale,')')
              WHEN TYPE_NAME(c.user_type_id) IN ('time','datetime2','datetimeoffset') THEN CONCAT('(',c.scale,')') ELSE '' END),
              CASE WHEN c.is_nullable=1 THEN 'YES' ELSE 'NO' END,OBJECT_DEFINITION(c.default_object_id),
              CASE WHEN c.is_identity=1 THEN 'identity' WHEN c.is_computed=1 THEN 'computed' WHEN c.generated_always_type<>0 THEN 'generated' ELSE '' END
              FROM sys.tables t JOIN sys.columns c ON t.object_id=c.object_id WHERE t.is_ms_shipped=0 ORDER BY 1,2,c.column_id",
        },
        "keys" => match engine {
            Engine::Mysql => "SELECT '',TABLE_NAME,INDEX_NAME,CASE WHEN INDEX_NAME='PRIMARY' THEN 'PRIMARY KEY' WHEN NON_UNIQUE=0 THEN 'UNIQUE' ELSE 'INDEX' END,
              COLUMN_NAME,CASE WHEN INDEX_TYPE<>'BTREE' OR SUB_PART IS NOT NULL THEN 'REVIEW' WHEN COLLATION='D' THEN 'DESC' ELSE 'ASC' END
              FROM information_schema.STATISTICS WHERE TABLE_SCHEMA=DATABASE() ORDER BY TABLE_NAME,INDEX_NAME,SEQ_IN_INDEX",
            Engine::Postgres => "SELECT n.nspname::text,t.relname::text,x.relname::text,
              CASE WHEN i.indisprimary THEN 'PRIMARY KEY' WHEN c.contype='u' THEN 'UNIQUE' WHEN i.indisunique THEN 'UNIQUE INDEX' ELSE 'INDEX' END,
              a.attname::text,CASE WHEN m.amname<>'btree' OR i.indpred IS NOT NULL OR i.indexprs IS NOT NULL OR i.indnatts<>i.indnkeyatts OR NOT i.indisvalid OR c.condeferrable OR i.indoption[k.pos]<>0 OR pg_get_indexdef(x.oid,k.pos+1,true)<>quote_ident(a.attname) THEN 'REVIEW' ELSE 'ASC' END
              FROM pg_index i JOIN pg_class x ON x.oid=i.indexrelid JOIN pg_class t ON t.oid=i.indrelid JOIN pg_namespace n ON n.oid=t.relnamespace
              JOIN pg_am m ON m.oid=x.relam LEFT JOIN pg_constraint c ON c.conindid=x.oid AND c.contype IN ('p','u')
              CROSS JOIN LATERAL generate_series(0,i.indnatts-1) k(pos) LEFT JOIN pg_attribute a ON a.attrelid=t.oid AND a.attnum=i.indkey[k.pos]
              WHERE n.nspname NOT IN ('information_schema','pg_catalog') AND n.nspname !~ '^pg_' AND NOT t.relispartition AND has_table_privilege(t.oid,'SELECT')
              ORDER BY 1,2,3,k.pos",
            Engine::SqlServer => "SELECT SCHEMA_NAME(t.schema_id),t.name,i.name,CASE WHEN i.is_primary_key=1 THEN 'PRIMARY KEY' WHEN i.is_unique_constraint=1 THEN 'UNIQUE' WHEN i.is_unique=1 THEN 'UNIQUE INDEX' ELSE 'INDEX' END,
              COL_NAME(t.object_id,k.column_id),CASE WHEN i.has_filter=1 OR i.is_disabled=1 OR k.is_included_column=1 OR i.type<>2 AND i.is_primary_key=0 THEN 'REVIEW' WHEN k.is_descending_key=1 THEN 'DESC' ELSE 'ASC' END
              FROM sys.tables t JOIN sys.indexes i ON t.object_id=i.object_id JOIN sys.index_columns k ON i.object_id=k.object_id AND i.index_id=k.index_id
              WHERE i.index_id>0 AND i.is_hypothetical=0 AND t.is_ms_shipped=0 ORDER BY 1,2,3,k.key_ordinal",
        },
        "checks" => match engine {
            Engine::Mysql => "SELECT '',t.TABLE_NAME,t.CONSTRAINT_NAME,c.CHECK_CLAUSE FROM information_schema.TABLE_CONSTRAINTS t JOIN information_schema.CHECK_CONSTRAINTS c ON c.CONSTRAINT_SCHEMA=t.TABLE_SCHEMA AND t.CONSTRAINT_NAME=c.CONSTRAINT_NAME WHERE t.TABLE_SCHEMA=DATABASE() AND t.CONSTRAINT_TYPE='CHECK'",
            Engine::Postgres => "SELECT n.nspname::text,t.relname::text,c.conname::text,pg_get_constraintdef(c.oid) FROM pg_constraint c JOIN pg_class t ON t.oid=c.conrelid JOIN pg_namespace n ON n.oid=t.relnamespace WHERE c.contype='c' AND n.nspname !~ '^pg_' AND has_table_privilege(t.oid,'SELECT')",
            Engine::SqlServer => "SELECT OBJECT_SCHEMA_NAME(parent_object_id),OBJECT_NAME(parent_object_id),name,definition FROM sys.check_constraints",
        },
        "links" => match engine {
            Engine::Mysql => "SELECT '',k.TABLE_NAME,k.COLUMN_NAME,'',k.REFERENCED_TABLE_NAME,k.REFERENCED_COLUMN_NAME,k.CONSTRAINT_NAME,r.DELETE_RULE,r.UPDATE_RULE
              FROM information_schema.KEY_COLUMN_USAGE k JOIN information_schema.REFERENTIAL_CONSTRAINTS r ON r.CONSTRAINT_SCHEMA=k.TABLE_SCHEMA AND r.TABLE_NAME=k.TABLE_NAME AND r.CONSTRAINT_NAME=k.CONSTRAINT_NAME WHERE k.TABLE_SCHEMA=DATABASE() AND k.REFERENCED_TABLE_SCHEMA=DATABASE() ORDER BY k.TABLE_NAME,k.CONSTRAINT_NAME,k.ORDINAL_POSITION",
            Engine::Postgres => "SELECT n.nspname::text,t.relname::text,a.attname::text,m.nspname::text,r.relname::text,b.attname::text,c.conname::text,
              CASE WHEN c.condeferrable OR NOT c.convalidated OR c.confmatchtype<>'s' THEN 'REVIEW' ELSE c.confdeltype::text END,c.confupdtype::text
              FROM pg_constraint c JOIN pg_class t ON t.oid=c.conrelid JOIN pg_namespace n ON n.oid=t.relnamespace
              JOIN pg_class r ON r.oid=c.confrelid JOIN pg_namespace m ON m.oid=r.relnamespace
              CROSS JOIN LATERAL generate_subscripts(c.conkey,1) AS k(i)
              JOIN pg_attribute a ON a.attrelid=t.oid AND a.attnum=c.conkey[k.i]
              JOIN pg_attribute b ON b.attrelid=r.oid AND b.attnum=c.confkey[k.i]
              WHERE c.contype='f' AND has_column_privilege(t.oid,a.attnum,'SELECT') AND has_column_privilege(r.oid,b.attnum,'SELECT') ORDER BY 1,2,7,k.i",
            Engine::SqlServer => "SELECT OBJECT_SCHEMA_NAME(k.parent_object_id),OBJECT_NAME(k.parent_object_id),COL_NAME(k.parent_object_id,parent_column_id),
              OBJECT_SCHEMA_NAME(k.referenced_object_id),OBJECT_NAME(k.referenced_object_id),COL_NAME(k.referenced_object_id,referenced_column_id),OBJECT_NAME(constraint_object_id),CASE WHEN f.is_disabled=1 OR f.is_not_trusted=1 THEN 'REVIEW' ELSE f.delete_referential_action_desc END,f.update_referential_action_desc
              FROM sys.foreign_key_columns k JOIN sys.foreign_keys f ON f.object_id=k.constraint_object_id ORDER BY constraint_object_id,constraint_column_id",
        },
        "sessions" => match engine {
            Engine::Mysql => "SELECT CAST(ID AS CHAR),USER,HOST,DB,COMMAND,STATE,CAST(TIME AS CHAR) FROM information_schema.PROCESSLIST WHERE ID<>CONNECTION_ID() ORDER BY TIME DESC",
            Engine::Postgres => "SELECT pid::text,usename::text,client_addr::text,datname::text,state,wait_event,EXTRACT(EPOCH FROM now()-state_change)::bigint::text FROM pg_stat_activity WHERE pid<>pg_backend_pid() AND backend_type='client backend' ORDER BY state_change",
            Engine::SqlServer => "SELECT CONVERT(varchar,s.session_id),s.login_name,s.host_name,DB_NAME(s.database_id),s.status,r.wait_type,CONVERT(varchar,DATEDIFF_BIG(second,COALESCE(r.start_time,s.last_request_end_time,s.login_time),GETDATE())) FROM sys.dm_exec_sessions s LEFT JOIN sys.dm_exec_requests r ON s.session_id=r.session_id WHERE s.is_user_process=1 AND s.session_id<>@@SPID",
        },
        "waits" => match engine {
            Engine::Mysql => "SELECT CAST(a.PROCESSLIST_ID AS CHAR),CAST(b.PROCESSLIST_ID AS CHAR),l.OBJECT_SCHEMA,l.OBJECT_NAME,l.LOCK_MODE FROM performance_schema.data_lock_waits w JOIN performance_schema.data_locks l ON l.ENGINE=w.ENGINE AND l.ENGINE_LOCK_ID=w.REQUESTING_ENGINE_LOCK_ID LEFT JOIN performance_schema.threads a ON a.THREAD_ID=w.REQUESTING_THREAD_ID LEFT JOIN performance_schema.threads b ON b.THREAD_ID=w.BLOCKING_THREAD_ID",
            Engine::Postgres => "SELECT a.pid::text,b.id::text,a.datname::text,a.wait_event_type,a.wait_event FROM pg_stat_activity a CROSS JOIN LATERAL unnest(pg_blocking_pids(a.pid)) b(id)",
            Engine::SqlServer => "SELECT CONVERT(varchar,session_id),CONVERT(varchar,blocking_session_id),DB_NAME(database_id),wait_resource,wait_type FROM sys.dm_exec_requests WHERE blocking_session_id<>0 AND wait_type LIKE 'LCK[_]%'",
        },
        "constraints" => {
            let sql = match engine {
                Engine::Mysql => "SELECT c.CONSTRAINT_NAME,c.CONSTRAINT_TYPE,
                COALESCE((SELECT GROUP_CONCAT(CONCAT(k.COLUMN_NAME, IFNULL(CONCAT(' → ', k.REFERENCED_TABLE_NAME, '.', k.REFERENCED_COLUMN_NAME),'')) ORDER BY k.ORDINAL_POSITION SEPARATOR ', ')
                FROM information_schema.KEY_COLUMN_USAGE k WHERE k.TABLE_SCHEMA=c.TABLE_SCHEMA AND k.TABLE_NAME=c.TABLE_NAME AND k.CONSTRAINT_NAME=c.CONSTRAINT_NAME),
                (SELECT ch.CHECK_CLAUSE FROM information_schema.CHECK_CONSTRAINTS ch WHERE ch.CONSTRAINT_SCHEMA=c.TABLE_SCHEMA AND ch.CONSTRAINT_NAME=c.CONSTRAINT_NAME LIMIT 1))
                FROM information_schema.TABLE_CONSTRAINTS c WHERE BINARY c.TABLE_SCHEMA=BINARY ? AND BINARY c.TABLE_NAME=BINARY ? AND c.CONSTRAINT_TYPE <> 'PRIMARY KEY'",
                Engine::Postgres => "SELECT c.conname::text, CASE c.contype WHEN 'f' THEN 'FOREIGN KEY' WHEN 'u' THEN 'UNIQUE' ELSE 'CHECK' END, pg_get_constraintdef(c.oid) FROM pg_constraint c JOIN pg_class t ON t.oid=c.conrelid JOIN pg_namespace n ON n.oid=t.relnamespace WHERE n.nspname=$1 AND t.relname=$2 AND c.contype IN ('c','u','f')",
                Engine::SqlServer => "SELECT c.CONSTRAINT_NAME,c.CONSTRAINT_TYPE,
                COALESCE(OBJECT_DEFINITION(OBJECT_ID(QUOTENAME(c.CONSTRAINT_SCHEMA)+'.'+QUOTENAME(c.CONSTRAINT_NAME))),
                (SELECT STRING_AGG(CONCAT(k.COLUMN_NAME, CASE WHEN r.COLUMN_NAME IS NULL THEN '' ELSE CONCAT(N' → ',r.TABLE_NAME,'.',r.COLUMN_NAME) END), ', ') WITHIN GROUP (ORDER BY k.ORDINAL_POSITION)
                FROM INFORMATION_SCHEMA.KEY_COLUMN_USAGE k
                LEFT JOIN INFORMATION_SCHEMA.REFERENTIAL_CONSTRAINTS f ON f.CONSTRAINT_SCHEMA=k.CONSTRAINT_SCHEMA AND f.CONSTRAINT_NAME=k.CONSTRAINT_NAME
                LEFT JOIN INFORMATION_SCHEMA.KEY_COLUMN_USAGE r ON r.CONSTRAINT_SCHEMA=f.UNIQUE_CONSTRAINT_SCHEMA AND r.CONSTRAINT_NAME=f.UNIQUE_CONSTRAINT_NAME AND r.ORDINAL_POSITION=k.ORDINAL_POSITION
                WHERE k.CONSTRAINT_SCHEMA=c.CONSTRAINT_SCHEMA AND k.CONSTRAINT_NAME=c.CONSTRAINT_NAME))
                FROM INFORMATION_SCHEMA.TABLE_CONSTRAINTS c WHERE c.TABLE_SCHEMA=@P1 AND c.TABLE_NAME=@P2 AND c.CONSTRAINT_TYPE <> 'PRIMARY KEY'",
            };
            return driver.text_rows(sql,&[ns,&table.name]).await
        }
        "accounts"=>match engine {
            Engine::Mysql=>"SELECT User,Host FROM mysql.user ORDER BY User,Host",
            Engine::Postgres=>"SELECT rolname::text, CASE WHEN rolcanlogin THEN 'LOGIN' ELSE 'ROLE' END FROM pg_roles ORDER BY rolname",
            Engine::SqlServer=>"SELECT name,type_desc FROM sys.database_principals WHERE type IN ('S','U','G','R','E','X') ORDER BY name",
        },
        "routines"=>match engine {
            Engine::Mysql=>"SELECT ROUTINE_NAME,ROUTINE_TYPE FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA=DATABASE() ORDER BY ROUTINE_NAME",
            Engine::Postgres=>"SELECT p.oid::regprocedure::text,CASE WHEN p.prokind='p' THEN 'PROCEDURE' ELSE 'FUNCTION' END,pg_get_functiondef(p.oid) FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND p.prokind IN ('f','p') AND has_schema_privilege(n.oid,'USAGE') ORDER BY 1",
            Engine::SqlServer=>"SELECT QUOTENAME(SCHEMA_NAME(schema_id))+'.'+QUOTENAME(name),type_desc,OBJECT_DEFINITION(object_id) FROM sys.objects WHERE type IN ('P','FN','TF','IF') AND is_ms_shipped=0 ORDER BY 1",
        },
        _=>return Err(invalid("未知对象类型"))
    };
    driver.text_rows(sql, &[]).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Design {
    kind: String,
    name: String,
    #[serde(default)]
    columns: Vec<String>,
    #[serde(default)]
    reference: Option<Relation>,
    #[serde(default)]
    targets: Vec<String>,
    #[serde(default)]
    action: String,
    update_action: Option<String>,
    #[serde(default)]
    value: String,
    #[serde(default)]
    replace: Option<String>,
}
pub(crate) fn checked(engine: Engine, name: &str) -> Result<String> {
    validate_name(name)?;
    if name.chars().any(char::is_control) {
        return Err(invalid("名称中不能包含控制字符"));
    }
    Ok(ident(engine, name))
}
fn keys(engine: Engine, names: &[String]) -> Result<String> {
    if names.is_empty()
        || names.iter().collect::<std::collections::HashSet<_>>().len() != names.len()
    {
        return Err(invalid("请选择不重复的字段"));
    }
    Ok(names
        .iter()
        .map(|n| checked(engine, n))
        .collect::<Result<Vec<_>>>()?
        .join(", "))
}
fn drop_clause(engine: Engine, kind: &str, name: &str) -> Result<String> {
    let keyword = match (engine, kind) {
        (Engine::Mysql, "FOREIGN KEY") => "FOREIGN KEY",
        (Engine::Mysql, "UNIQUE") => "INDEX",
        (Engine::Mysql, "CHECK") => "CHECK",
        (_, "FOREIGN KEY" | "UNIQUE" | "CHECK") => "CONSTRAINT",
        _ => return Err(invalid("约束类型无效")),
    };
    Ok(format!("DROP {keyword} {}", checked(engine, name)?))
}
pub fn sql(engine: Engine, table: &Relation, d: Design) -> Result<String> {
    table.validate(engine)?;
    let target = table.qualified(engine);
    let name = checked(engine, &d.name)?;
    let op = d.action.as_str();
    let value = &d.value;
    let definition = match d.kind.as_str() {
        "select" => {
            let fields = if d.columns.is_empty() {
                "*".into()
            } else {
                keys(engine, &d.columns)?
            };
            let filter = match op {
                "" => String::new(),
                "IS NULL" | "IS NOT NULL" => format!(" WHERE {} {op}", checked(engine, value)?),
                _ => return Err(invalid("筛选条件无效")),
            };
            let order = match d.targets.as_slice() {
                [] => String::new(),
                [field, dir] if matches!(dir.as_str(), "ASC" | "DESC") => {
                    format!(" ORDER BY {} {dir}", checked(engine, field)?)
                }
                _ => return Err(invalid("排序无效")),
            };
            let limit = d
                .name
                .parse::<u16>()
                .ok()
                .filter(|v| *v > 0 && *v <= 10000)
                .ok_or_else(|| invalid("行数应为 1 到 10000"))?;
            return Ok(if engine == Engine::SqlServer {
                format!("SELECT TOP ({limit}) {fields} FROM {target}{filter}{order};")
            } else {
                format!("SELECT {fields} FROM {target}{filter}{order} LIMIT {limit};")
            });
        }
        "options" => {
            let clause = match engine {
                Engine::Mysql if matches!(op, "DYNAMIC" | "COMPACT" | "DEFAULT") => {
                    format!("ROW_FORMAT={op}")
                }
                Engine::Postgres if matches!(op, "70" | "80" | "90" | "100") => {
                    format!("SET (fillfactor = {op})")
                }
                Engine::SqlServer if matches!(op, "AUTO" | "TABLE") => {
                    format!("SET (LOCK_ESCALATION = {op})")
                }
                _ => return Err(invalid("不支持的表选项")),
            };
            return Ok(format!("ALTER TABLE {target} {clause};"));
        }
        "user" => {
            return Ok(match engine {
                Engine::Mysql => format!(
                    "CREATE USER {name}@{} ACCOUNT LOCK;",
                    checked(engine, value)?
                ),
                Engine::Postgres => format!("CREATE ROLE {name} NOLOGIN;"),
                Engine::SqlServer => format!("CREATE USER {name} WITHOUT LOGIN;"),
            })
        }
        "role" => return Ok(format!("CREATE ROLE {name};")),
        "backup" | "restore" if engine == Engine::SqlServer => {
            if value.is_empty() || value.chars().any(char::is_control) {
                return Err(invalid("请输入服务器文件路径"));
            }
            let path = value.replace('\'', "''");
            let db = checked(engine, &table.database)?;
            return Ok(if d.kind == "backup" {
                format!("BACKUP DATABASE {db} TO DISK = N'{path}' WITH COPY_ONLY, CHECKSUM, STATS = 10;")
            } else {
                format!("RESTORE DATABASE {db} FROM DISK = N'{path}' WITH CHECKSUM, STATS = 10;")
            });
        }
        "drop" => {
            return Ok(format!(
                "ALTER TABLE {target} {};",
                drop_clause(engine, op, &d.name)?
            ))
        }
        "grant" | "revoke" => {
            if !matches!(op, "SELECT" | "INSERT" | "UPDATE" | "DELETE" | "REFERENCES") {
                return Err(invalid("权限无效"));
            }
            let user = if engine == Engine::Mysql {
                format!("{name}@{}", checked(engine, value)?)
            } else {
                name
            };
            let object = if engine == Engine::SqlServer {
                format!("OBJECT::{target}")
            } else {
                target
            };
            return Ok(if d.kind == "grant" {
                format!("GRANT {op} ON {object} TO {user};")
            } else {
                format!("REVOKE {op} ON {object} FROM {user};")
            });
        }
        "UNIQUE" => format!("UNIQUE ({})", keys(engine, &d.columns)?),
        "CHECK" => {
            if d.columns.len() != 1
                || !matches!(op, ">" | "<" | ">=" | "<=" | "=" | "<>")
                || !value.parse::<f64>().is_ok_and(f64::is_finite)
                || !value
                    .bytes()
                    .all(|c| c.is_ascii_digit() || b".-+".contains(&c))
            {
                return Err(invalid("请选择一个字段并填写有效数字"));
            }
            format!("CHECK ({} {op} {value})", keys(engine, &d.columns)?)
        }
        "FOREIGN KEY" => {
            let other = d.reference.ok_or_else(|| invalid("请选择引用表"))?;
            other.validate(engine)?;
            if other.database != table.database
                || d.columns.len() != d.targets.len()
                || !matches!(op, "NO ACTION" | "SET NULL" | "CASCADE")
            {
                return Err(invalid("请逐一匹配当前库的引用字段和删除规则"));
            }
            let update = d.update_action.as_deref().unwrap_or("NO ACTION");
            if !matches!(update, "NO ACTION" | "CASCADE" | "SET NULL") {
                return Err(invalid("更新规则无效"));
            }
            format!(
                "FOREIGN KEY ({}) REFERENCES {} ({}) ON DELETE {op} ON UPDATE {update}",
                keys(engine, &d.columns)?,
                other.qualified(engine),
                keys(engine, &d.targets)?
            )
        }
        _ => return Err(invalid("无效的变更类型")),
    };
    let prefix = if let Some(old) = d.replace {
        let drop = drop_clause(engine, &d.kind, &old)?;
        if engine == Engine::SqlServer {
            return Ok(format!("SET XACT_ABORT ON;\nBEGIN TRANSACTION;\nALTER TABLE {target} {drop};\nALTER TABLE {target} ADD CONSTRAINT {name} {definition};\nCOMMIT TRANSACTION;"));
        }
        format!("{drop},\n  ")
    } else {
        String::new()
    };
    Ok(format!(
        "ALTER TABLE {target} {prefix}ADD CONSTRAINT {name} {definition};"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dialect_and_input_checks() {
        for engine in [Engine::Mysql, Engine::SqlServer, Engine::Postgres] {
            let t = Relation {
                database: "db".into(),
                schema: (engine != Engine::Mysql).then(|| "s".into()),
                name: "t".into(),
            };
            let change = |kind: &str, action: &str| {
                serde_json::from_value(serde_json::json!({"kind":kind,"name":"100","action":action,"columns":["id"],"value":"localhost"})).unwrap()
            };
            assert_eq!(
                sql(engine, &t, change("select", ""))
                    .unwrap()
                    .contains("TOP"),
                engine == Engine::SqlServer
            );
            assert!(sql(engine, &t, change("grant", "SELECT"))
                .unwrap()
                .contains("GRANT SELECT"));
            assert!(sql(engine, &t, change("grant", "INVALID")).is_err());
            assert!(sql(engine, &t, change("CHECK", ">=")).is_err());
            assert!(sql(engine, &t, change("user", "")).is_ok());
        }
    }

    #[test]
    fn constraint_sql() {
        let t = Relation {
            database: "lab".into(),
            schema: None,
            name: "a".into(),
        };
        let make = |op: &str| {
            serde_json::from_value(serde_json::json!({"kind":"FOREIGN KEY","name":"fk","columns":["x","y"],"reference":{"database":"lab","schema":null,"name":"b"},"targets":["a","b"],"action":op,"replace":"old"})).unwrap()
        };
        assert!(sql(Engine::Mysql, &t, make("CASCADE"))
            .unwrap()
            .contains("DROP FOREIGN KEY"));
        assert!(sql(Engine::Mysql, &t, make("other")).is_err());
        let mut change = make("NO ACTION");
        change.update_action = Some("CASCADE".into());
        assert!(sql(Engine::Mysql, &t, change)
            .unwrap()
            .contains("ON UPDATE CASCADE"));
        let mut change = make("CASCADE");
        change.update_action = Some("invalid".into());
        assert!(sql(Engine::Mysql, &t, change).is_err());
    }
}
