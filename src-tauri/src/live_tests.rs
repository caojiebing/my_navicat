use crate::{
    dataset::{GridOptions, Relation},
    driver::Driver,
    export::ExportTarget,
    model::{CatalogRequest, ConnectionConfig, Engine, ErrorKind, ObjectKind, TlsMode},
    row_edit::RowEdit,
    session::Session,
};
use zeroize::Zeroizing;

async fn check_queries(engine: Engine, prefix: &str, port: u16, schema: Option<&str>) {
    let (config, password) = fixture_config(engine, prefix, port);
    let session = Session::open(config, password).await.unwrap();
    let cancel = tokio_util::sync::CancellationToken::new();
    let (context_sql, context) = match engine {
        Engine::Mysql => ("SELECT DATABASE()", "information_schema"),
        Engine::Postgres => ("SELECT current_database()", "postgres"),
        Engine::SqlServer => ("SELECT DB_NAME()", "master"),
    };
    let switched = session.query(context, context_sql, &cancel).await.unwrap();
    assert!(switched.error.is_none());
    assert_eq!(switched.sets[0].rows[0][0].as_deref(), Some(context));
    let script = if engine == Engine::SqlServer {
        "SELECT N'a;b' AS label;\nGO\nSELECT 2 AS number;"
    } else {
        "SELECT 'a;b' AS label; SELECT 2 AS number;"
    };
    let results = session.query("pilot_lab", script, &cancel).await.unwrap();
    assert!(results.error.is_none());
    assert_eq!(results.sets.len(), 2);
    assert_eq!(results.sets[0].rows[0][0].as_deref(), Some("a;b"));
    assert_eq!(results.sets[1].rows[0][0].as_deref(), Some("2"));

    let name = format!(
        "datapilot_test_{}",
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    );
    let table = Relation {
        database: "pilot_lab".into(),
        schema: schema.map(str::to_owned),
        name,
    };
    let qualified = table.qualified(engine);
    let text_type = if engine == Engine::SqlServer {
        "nvarchar"
    } else {
        "varchar"
    };
    let setup = format!(
        "CREATE TABLE {qualified} (tenant {text_type}(16), id INTEGER, note {text_type}(256) NULL, PRIMARY KEY (tenant,id));
        INSERT INTO {qualified} (tenant,id) VALUES ('A', 7), ('B', 7);"
    );
    let output = session.query("pilot_lab", &setup, &cancel).await.unwrap();
    assert!(output.error.is_none(), "{:?}", output.error);
    let page = session.page(&table, 1, 100).await.unwrap();
    assert_eq!(page.rows.len(), 2);
    let key = page.row_keys[0].clone().unwrap();
    assert!(session
        .delete_row(&table, vec!["invalid".into(), "id".into()], key.clone())
        .await
        .is_err());
    session
        .delete_row(&table, page.key_columns, key)
        .await
        .unwrap();
    let page = session.page(&table, 1, 100).await.unwrap();
    assert_eq!(page.rows, [vec![Some("B".into()), Some("7".into()), None]]);
    let insert: RowEdit = serde_json::from_value(serde_json::json!({
        "mode": "insert", "values": [
            { "column": "tenant", "value": "中文" }, { "column": "id", "value": "18" },
            { "column": "note", "value": "匹配 100%_, \"测试\"\n第二行" }
        ]
    }))
    .unwrap();
    session.save_row(&table, &insert).await.unwrap();
    let filter: GridOptions = serde_json::from_value(serde_json::json!({
        "filter": { "column": "note", "operator": "contains", "value": "100%_" },
        "sort": { "column": "id", "descending": true }
    }))
    .unwrap();
    let filtered = session.grid(&table, 1, 100, Some(&filter)).await.unwrap();
    assert_eq!(filtered.rows.len(), 1);
    assert_eq!(filtered.rows[0][0].as_deref(), Some("中文"));
    assert_eq!(filtered.editable_columns, ["tenant", "id", "note"]);

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("data.csv");
    assert_eq!(
        session
            .export_csv(&table, &filter, &path, &cancel)
            .await
            .unwrap()
            .rows,
        1
    );
    let csv = std::fs::read_to_string(&path).unwrap();
    assert!(csv.contains("\"中文\",\"18\",\"匹配 100%_, \"\"测试\"\"\n第二行\""));
    assert!(session
        .export_csv(&table, &filter, &path, &cancel)
        .await
        .is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), csv);
    let ddl = session.table_ddl(&table).await.unwrap();
    assert!(ddl.contains("CREATE TABLE") && ddl.contains("PRIMARY KEY"));
    assert!(!ddl.contains("INSERT INTO"));

    let update: RowEdit = serde_json::from_value(serde_json::json!({
        "mode": "update", "keyColumns": filtered.key_columns, "key": filtered.row_keys[0],
        "values": [{ "column": "note", "value": "", "previous": filtered.rows[0][2] }]
    }))
    .unwrap();
    session.save_row(&table, &update).await.unwrap();
    assert!(session.save_row(&table, &update).await.is_err());
    let sort: GridOptions = serde_json::from_value(serde_json::json!({
        "sort": { "column": "id", "descending": true }
    }))
    .unwrap();
    let ordered = session.grid(&table, 1, 100, Some(&sort)).await.unwrap();
    assert_eq!(ordered.rows[0][2].as_deref(), Some(""));
    assert_eq!(ordered.rows[1][2], None);
    assert_eq!(ordered.rows[0][1].as_deref(), Some("18"));

    let batch = |second_previous: Option<&str>| -> Vec<RowEdit> {
        serde_json::from_value(serde_json::json!([
            { "mode": "update", "keyColumns": ordered.key_columns, "key": ordered.row_keys[0],
              "values": [{ "column": "note", "previous": "", "value": "first" }] },
            { "mode": "update", "keyColumns": ordered.key_columns, "key": ordered.row_keys[1],
              "values": [{ "column": "note", "previous": second_previous, "value": "second" }] }
        ]))
        .unwrap()
    };
    assert!(session
        .save_rows(&table, &batch(Some("stale")))
        .await
        .is_err());
    let unchanged = session.grid(&table, 1, 100, Some(&sort)).await.unwrap();
    assert_eq!(unchanged.rows, ordered.rows);
    session.save_rows(&table, &batch(None)).await.unwrap();
    let updated = session.grid(&table, 1, 100, Some(&sort)).await.unwrap();
    assert_eq!(updated.rows[0][2].as_deref(), Some("first"));
    assert_eq!(updated.rows[1][2].as_deref(), Some("second"));
    let output = session
        .query("pilot_lab", &format!("DROP TABLE {qualified}"), &cancel)
        .await
        .unwrap();
    assert!(output.error.is_none(), "{:?}", output.error);
}

#[tokio::test]
#[ignore = "queries and writes only to the isolated MySQL fixture"]
async fn live_queries_mysql() {
    check_queries(Engine::Mysql, "MYSQL", 13306, None).await;
}

#[tokio::test]
#[ignore = "queries and writes only to the isolated PostgreSQL fixture"]
async fn live_queries_postgres() {
    check_queries(Engine::Postgres, "PG", 15432, Some("public")).await;
}

#[tokio::test]
#[ignore = "queries and writes only to the isolated SQL Server fixture"]
async fn live_queries_sql_server() {
    check_queries(Engine::SqlServer, "MSSQL", 11433, Some("dbo")).await;
}

async fn check_data(engine: Engine, prefix: &str, port: u16, schema: Option<&str>) {
    let (config, password) = fixture_config(engine, prefix, port);
    let out = std::env::var_os("PILOT_DATA_EXPORT_DIR")
        .map(std::path::PathBuf::from)
        .expect("set the test output directory");
    let session = Session::open(config, password).await.unwrap();
    let table = Relation {
        database: "pilot_lab".into(),
        schema: schema.map(str::to_owned),
        name: "分页验收".into(),
    };

    let first = session.page(&table, 1, 1000).await.unwrap();
    let second = session.page(&table, 2, 1000).await.unwrap();
    assert_eq!(first.columns, ["id", "body", "raw", "decorated"]);
    assert_eq!(first.rows.len(), 1000);
    assert!(first.has_next && first.stable_order);
    assert_eq!(first.rows[0][1].as_deref(), Some("中文'测试"));
    assert_eq!(first.rows[1][1].as_deref(), Some(""));
    assert_eq!(first.rows[2][1].as_deref(), None);
    assert_eq!(
        first.rows[0][2].as_deref().map(str::to_ascii_lowercase),
        Some(if engine == Engine::Postgres {
            "\\x00ff".into()
        } else {
            "0x00ff".into()
        })
    );
    assert_eq!(second.rows.len(), 2);
    assert_eq!(second.rows[0][0].as_deref(), Some("1001"));
    assert!(!second.has_next);

    let cancel = tokio_util::sync::CancellationToken::new();
    for (scope, table, count, rows) in
        [("table", Some(table), 1, 1002), ("database", None, 2, 1003)]
    {
        let target = ExportTarget {
            database: "pilot_lab".into(),
            table,
        };
        let file = out.join(format!("{prefix}-{scope}.sql"));
        std::fs::write(&file, "old export").unwrap();
        let result = session
            .export(&target, &file, &cancel, |_| {})
            .await
            .unwrap();
        assert_eq!((result.tables, result.rows), (count, rows));
        let content = std::fs::read_to_string(&file).unwrap();
        assert!(content.contains("CREATE TABLE"));
        assert!(content.contains("分页验收"));
        assert_eq!(content.matches("INSERT INTO ").count() as u64, rows);
    }
}

#[tokio::test]
#[ignore = "uses the PostgreSQL pagination and export fixture"]
async fn live_data_postgres() {
    check_data(Engine::Postgres, "PG", 15432, Some("public")).await;
}

#[tokio::test]
#[ignore = "uses the MySQL pagination and export fixture"]
async fn live_data_mysql() {
    check_data(Engine::Mysql, "MYSQL", 13306, None).await;
}

#[tokio::test]
#[ignore = "uses the SQL Server pagination and export fixture"]
async fn live_data_sql_server() {
    check_data(Engine::SqlServer, "MSSQL", 11433, Some("dbo")).await;
}

fn fixture_config(
    engine: Engine,
    prefix: &str,
    port: u16,
) -> (ConnectionConfig, Zeroizing<String>) {
    let read = |key: &str| std::env::var(format!("PILOT_{prefix}_{key}")).ok();
    let secret = read("PASSWORD").expect("configure the isolated test database password");
    let config = ConnectionConfig {
        name: "Integration test".into(),
        engine,
        host: read("HOST").unwrap_or_else(|| "127.0.0.1".into()),
        port: read("PORT")
            .map(|port| port.parse().unwrap())
            .unwrap_or(port),
        user: read("USER").unwrap_or_else(|| "pilot".into()),
        database: read("CONNECT_DATABASE").unwrap_or_default(),
        charset: match engine {
            Engine::Mysql => "utf8mb4",
            Engine::Postgres => "UTF8",
            Engine::SqlServer => "Unicode",
        }
        .into(),
        timeout_seconds: 10,
        tls: if read("TLS").as_deref() == Some("verify") {
            TlsMode::Verify
        } else {
            TlsMode::Disabled
        },
        ssh: None,
        client_certificate: String::new(),
        client_key: String::new(),
        ca_certificate: read("CA_CERT").unwrap_or_default(),
        group: String::new(),
    };
    (config, Zeroizing::new(secret))
}

async fn check(engine: Engine, prefix: &str, port: u16, default_db: &str, schema: Option<&str>) {
    let (config, secret) = fixture_config(engine, prefix, port);
    let database =
        std::env::var(format!("PILOT_{prefix}_DATABASE")).unwrap_or_else(|_| default_db.into());

    let session = Session::open(config.clone(), secret.clone()).await.unwrap();
    let databases = session.catalog(CatalogRequest::Databases).await.unwrap();
    assert!(databases.contains(&database), "{databases:?}");
    if let Some(schema) = schema {
        let schemas = session
            .catalog(CatalogRequest::Schemas {
                database: database.clone(),
            })
            .await
            .unwrap();
        assert!(schemas.iter().any(|name| name == schema), "{schemas:?}");
    }
    let tables = session
        .catalog(CatalogRequest::Objects {
            database: database.clone(),
            schema: schema.map(str::to_owned),
            kind: ObjectKind::Table,
        })
        .await
        .unwrap();
    assert!(tables.iter().any(|name| name == "连接验收"), "{tables:?}");
    let views = session
        .catalog(CatalogRequest::Objects {
            database,
            schema: schema.map(str::to_owned),
            kind: ObjectKind::View,
        })
        .await
        .unwrap();
    assert!(views.iter().any(|name| name == "验收视图"), "{views:?}");
    drop(session);
    let invalid = Session::open(
        config.clone(),
        Zeroizing::new("incorrect-fixture-password".into()),
    )
    .await;
    assert!(matches!(invalid, Err(error) if error.kind == ErrorKind::Authentication));
    let reconnected = Session::open(config, secret).await.unwrap();
    assert!(!reconnected
        .catalog(CatalogRequest::Databases)
        .await
        .unwrap()
        .is_empty());
}

async fn check_completion(
    engine: Engine,
    prefix: &str,
    port: u16,
    name: &str,
    schema: Option<&str>,
) {
    let (config, secret) = fixture_config(engine, prefix, port);
    let session = Session::open(config, secret).await.unwrap();
    let items = session.query_objects("pilot_lab").await.unwrap();
    assert!(items
        .iter()
        .any(|item| item.name == name && !item.view && item.schema.as_deref() == schema));
    let relation = Relation {
        database: "pilot_lab".into(),
        schema: schema.map(str::to_owned),
        name: name.into(),
    };
    assert!(session
        .query_columns(&relation)
        .await
        .unwrap()
        .iter()
        .any(|name| name == "id"));
    if engine == Engine::SqlServer {
        assert!(items
            .iter()
            .any(|item| item.name == "验收视图" && item.view));
        let view = Relation {
            name: "验收视图".into(),
            ..relation
        };
        assert_eq!(
            session.query_columns(&view).await.unwrap(),
            ["id", "description"]
        );
        let other = session.query_objects("master").await.unwrap();
        assert!(!other.iter().any(|item| item.name == name));
    }
}

#[tokio::test]
#[ignore = "reads metadata only from the isolated MySQL fixture"]
async fn live_completion_mysql() {
    check_completion(Engine::Mysql, "MYSQL", 13306, "分页验收", None).await;
}

#[tokio::test]
#[ignore = "reads metadata only from the isolated PostgreSQL fixture"]
async fn live_completion_postgres() {
    check_completion(Engine::Postgres, "PG", 15432, "分页验收", Some("public")).await;
}

#[tokio::test]
#[ignore = "reads metadata only from the isolated SQL Server fixture"]
async fn live_completion_sql_server() {
    check_completion(Engine::SqlServer, "MSSQL", 11433, "连接验收", Some("dbo")).await;
}

#[tokio::test]
#[ignore = "uses an isolated MySQL test instance"]
async fn live_mysql() {
    check(Engine::Mysql, "MYSQL", 13306, "pilot_lab", None).await;
}

#[tokio::test]
#[ignore = "uses an isolated PostgreSQL test instance"]
async fn live_postgres() {
    check(Engine::Postgres, "PG", 15432, "pilot_lab", Some("public")).await;
}

#[tokio::test]
#[ignore = "uses an isolated SQL Server test instance"]
async fn live_sql_server() {
    check(Engine::SqlServer, "MSSQL", 11433, "pilot_lab", Some("dbo")).await;
}

#[tokio::test]
#[ignore = "uses isolated SQL Server with a private CA absent from the system store"]
async fn live_sql_server_certificate_modes() {
    let (mut config, secret) = fixture_config(Engine::SqlServer, "MSSQL", 11433);
    config.tls = TlsMode::Verify;
    assert!(
        config.custom_ca().is_some(),
        "configure the fixture CA path"
    );
    assert!(Driver::connect(&config, config.initial_database(), &secret)
        .await
        .is_ok());

    let ca = std::mem::take(&mut config.ca_certificate);
    let untrusted = Driver::connect(&config, config.initial_database(), &secret).await;
    #[cfg(windows)]
    assert!(matches!(untrusted, Err(error) if error.kind == ErrorKind::UntrustedCertificate));
    #[cfg(not(windows))]
    assert!(matches!(untrusted, Err(error) if error.kind == ErrorKind::Tls));

    config.ca_certificate = ca;
    config.tls = TlsMode::TrustServerCertificate;
    let Driver::SqlServer(mut connection) =
        Driver::connect(&config, config.initial_database(), &secret)
            .await
            .unwrap()
    else {
        panic!("expected the SQL Server driver")
    };
    let row = connection
        .simple_query(
            "SELECT encrypt_option FROM sys.dm_exec_connections WHERE session_id = @@SPID",
        )
        .await
        .unwrap()
        .into_row()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.get::<&str, _>(0), Some("TRUE"));
}
