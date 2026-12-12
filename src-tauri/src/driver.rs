use sqlx::{
    mysql::{MySqlConnectOptions, MySqlSslMode},
    postgres::{PgConnectOptions, PgSslMode},
    Connection, MySqlConnection, PgConnection,
};
use tiberius::{AuthMethod, Client, Config, EncryptionLevel};
use tokio::net::TcpStream;
use tokio_util::compat::{Compat, TokioAsyncReadCompatExt};

use crate::model::{
    AppError, CatalogRequest, ConnectionConfig, Engine, ErrorKind, ObjectKind, Result, TlsMode,
};

pub type SqlServerClient = Client<Compat<TcpStream>>;

pub enum Driver {
    Mysql(MySqlConnection),
    SqlServer(SqlServerClient),
    Postgres(PgConnection),
}

impl Driver {
    pub async fn connect(
        config: &ConnectionConfig,
        database: &str,
        password: &str,
    ) -> Result<Self> {
        config.validate_tls()?;
        let ca = config.custom_ca();
        let result = match config.engine {
            Engine::Mysql => {
                let mode = match config.tls {
                    TlsMode::Verify | TlsMode::TrustServerCertificate => {
                        MySqlSslMode::VerifyIdentity
                    }
                    TlsMode::Disabled => MySqlSslMode::Disabled,
                };
                let mut options = MySqlConnectOptions::new()
                    .host(&config.host)
                    .port(config.port)
                    .username(&config.user)
                    .password(password)
                    .charset(&config.charset)
                    .ssl_mode(mode);
                if !database.is_empty() {
                    options = options.database(database);
                }
                if matches!(config.tls, TlsMode::Verify) && !config.client_certificate.is_empty() {
                    options = options
                        .ssl_client_cert(&config.client_certificate)
                        .ssl_client_key(&config.client_key);
                }
                if let Some(file) = ca {
                    options = options.ssl_ca(file);
                }
                MySqlConnection::connect_with(&options)
                    .await
                    .map(Self::Mysql)
                    .map_err(sqlx_error)
            }
            Engine::Postgres => {
                let mode = match config.tls {
                    TlsMode::Verify | TlsMode::TrustServerCertificate => PgSslMode::VerifyFull,
                    TlsMode::Disabled => PgSslMode::Disable,
                };
                let mut options = PgConnectOptions::new_without_pgpass()
                    .host(&config.host)
                    .port(config.port)
                    .username(&config.user)
                    .password(password)
                    .database(database)
                    .ssl_mode(mode);
                if matches!(config.tls, TlsMode::Verify) && !config.client_certificate.is_empty() {
                    options = options
                        .ssl_client_cert(&config.client_certificate)
                        .ssl_client_key(&config.client_key);
                }
                if let Some(file) = ca {
                    options = options.ssl_root_cert(file);
                }
                PgConnection::connect_with(&options)
                    .await
                    .map(Self::Postgres)
                    .map_err(sqlx_error)
            }
            Engine::SqlServer => {
                let mut options = Config::new();
                options.host(&config.host);
                options.port(config.port);
                options.database(database);
                options.application_name("DataPilot");
                options.authentication(AuthMethod::sql_server(&config.user, password));
                options.encryption(match config.tls {
                    TlsMode::Verify | TlsMode::TrustServerCertificate => EncryptionLevel::Required,
                    TlsMode::Disabled => EncryptionLevel::Off,
                });
                if matches!(config.tls, TlsMode::TrustServerCertificate) {
                    options.trust_cert();
                } else if let Some(file) = ca {
                    options.trust_cert_ca(file);
                }
                let tcp = TcpStream::connect((config.host.as_str(), config.port))
                    .await
                    .map_err(network_error)?;
                tcp.set_nodelay(true).map_err(network_error)?;
                Client::connect(options, tcp.compat())
                    .await
                    .map(Self::SqlServer)
                    .map_err(tds_error)
            }
        };
        result.map_err(|error| error.redact(password))
    }

    pub async fn catalog(&mut self, request: CatalogRequest) -> Result<Vec<String>> {
        match self {
            Self::Mysql(connection) => mysql_catalog(connection, request).await,
            Self::Postgres(connection) => postgres_catalog(connection, request).await,
            Self::SqlServer(connection) => sql_server_catalog(connection, request).await,
        }
    }

    pub async fn ping(&mut self) -> Result<()> {
        match self {
            Self::Mysql(connection) => connection.ping().await.map_err(sqlx_error),
            Self::Postgres(connection) => connection.ping().await.map_err(sqlx_error),
            Self::SqlServer(connection) => {
                connection
                    .simple_query("SELECT 1")
                    .await
                    .map_err(tds_error)?
                    .into_results()
                    .await
                    .map_err(tds_error)?;
                Ok(())
            }
        }
    }
}

fn invalid_scope() -> AppError {
    AppError::new(ErrorKind::Validation, "当前数据库不支持此目录分类")
}

fn network_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(ErrorKind::Network, error.to_string())
}

pub(crate) fn sqlx_error(error: sqlx::Error) -> AppError {
    let kind = match &error {
        sqlx::Error::Io(_) | sqlx::Error::Protocol(_) => ErrorKind::Network,
        sqlx::Error::Tls(_) => ErrorKind::Tls,
        sqlx::Error::Database(server) => match server.code().as_deref() {
            Some("28P01" | "28000" | "1045") => ErrorKind::Authentication,
            Some("42501" | "1044" | "1142" | "1227") => ErrorKind::Permission,
            _ => {
                // MySQL SQLx exposes SQLSTATE; vendor codes distinguish some 42000 errors.
                if let Some(mysql) = server.try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>() {
                    match mysql.number() {
                        1045 => ErrorKind::Authentication,
                        1044 | 1142 | 1227 => ErrorKind::Permission,
                        2026 | 3159 => ErrorKind::Tls,
                        _ => ErrorKind::Database,
                    }
                } else {
                    ErrorKind::Database
                }
            }
        },
        _ => ErrorKind::Database,
    };
    AppError::new(kind, error.to_string())
}

pub(crate) fn tds_error(error: tiberius::error::Error) -> AppError {
    use tiberius::error::Error;
    let kind = match &error {
        Error::Io {
            kind: std::io::ErrorKind::InvalidData | std::io::ErrorKind::InvalidInput,
            ..
        } => ErrorKind::Tls,
        Error::Io { .. } => ErrorKind::Network,
        Error::Tls(message) if message.contains("-2146762487") => {
            return AppError::new(
                ErrorKind::UntrustedCertificate,
                "Windows 无法信任服务器证书的签发机构（0x800B0109）",
            );
        }
        Error::Tls(_) => ErrorKind::Tls,
        Error::Server(server) => match server.code() {
            18452 | 18456 | 18487 | 18488 => ErrorKind::Authentication,
            229 | 230 | 262 | 916 | 4060 => ErrorKind::Permission,
            _ => ErrorKind::Database,
        },
        _ => ErrorKind::Database,
    };
    AppError::new(kind, error.to_string())
}

async fn mysql_catalog(
    connection: &mut MySqlConnection,
    request: CatalogRequest,
) -> Result<Vec<String>> {
    let names = match request {
        CatalogRequest::Databases => {
            sqlx::query_scalar(
                "SELECT CONVERT(SCHEMA_NAME USING utf8mb4) COLLATE utf8mb4_general_ci FROM information_schema.SCHEMATA ORDER BY SCHEMA_NAME",
            )
            .fetch_all(connection)
            .await
        }
        CatalogRequest::Objects {
            database,
            schema: None,
            kind,
        } => {
            use ObjectKind::*;
            match kind {
                Table | View => {
                    let table_type = if kind == Table { "BASE TABLE" } else { "VIEW" };
                    sqlx::query_scalar("SELECT CONVERT(TABLE_NAME USING utf8mb4) COLLATE utf8mb4_general_ci FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? AND TABLE_TYPE = ? ORDER BY TABLE_NAME")
                        .bind(database).bind(table_type).fetch_all(connection).await
                }
                Function | Procedure => {
                    let routine_type = if kind == Function { "FUNCTION" } else { "PROCEDURE" };
                    sqlx::query_scalar("SELECT CONVERT(ROUTINE_NAME USING utf8mb4) COLLATE utf8mb4_general_ci FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = ? AND ROUTINE_TYPE = ? ORDER BY ROUTINE_NAME")
                        .bind(database).bind(routine_type).fetch_all(connection).await
                }
                Event => {
                    sqlx::query_scalar("SELECT CONVERT(EVENT_NAME USING utf8mb4) COLLATE utf8mb4_general_ci FROM information_schema.EVENTS WHERE EVENT_SCHEMA = ? ORDER BY EVENT_NAME")
                        .bind(database).fetch_all(connection).await
                }
                _ => return Err(invalid_scope()),
            }
        }
        _ => return Err(invalid_scope()),
    };
    names.map_err(sqlx_error)
}

async fn postgres_catalog(
    connection: &mut PgConnection,
    request: CatalogRequest,
) -> Result<Vec<String>> {
    let names = match request {
        CatalogRequest::Databases => sqlx::query_scalar(
            "SELECT datname::text FROM pg_catalog.pg_database
             WHERE datallowconn AND NOT datistemplate
             AND pg_catalog.has_database_privilege(datname, 'CONNECT') ORDER BY datname",
        ).fetch_all(connection).await,
        CatalogRequest::Schemas { .. } => sqlx::query_scalar(
            "SELECT nspname::text FROM pg_catalog.pg_namespace
             WHERE nspname NOT IN ('pg_catalog', 'information_schema', 'pg_toast')
             AND nspname !~ '^pg_(temp|toast_temp)_[0-9]+$'
             AND pg_catalog.has_schema_privilege(oid, 'USAGE') ORDER BY nspname",
        ).fetch_all(connection).await,
        CatalogRequest::Objects { schema: Some(schema), kind: ObjectKind::Function, .. } => {
            sqlx::query_scalar(
                "SELECT p.proname::text || '(' || pg_catalog.pg_get_function_identity_arguments(p.oid) || ')'
                 FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
                 WHERE n.nspname = $1 AND p.prokind <> 'p' ORDER BY 1",
            ).bind(schema).fetch_all(connection).await
        }
        CatalogRequest::Objects { schema: Some(schema), kind, .. } => {
            let code = match kind {
                ObjectKind::Table => "rpf",
                ObjectKind::View => "v",
                ObjectKind::MaterializedView => "m",
                ObjectKind::Sequence => "S",
                _ => return Err(invalid_scope()),
            };
            sqlx::query_scalar(
                "SELECT c.relname::text
                 FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                 WHERE n.nspname = $1 AND pg_catalog.strpos($2, c.relkind::text) > 0
                 ORDER BY c.relname",
            ).bind(schema).bind(code).fetch_all(connection).await
        }
        _ => return Err(invalid_scope()),
    };
    names.map_err(sqlx_error)
}

async fn sql_server_catalog(
    connection: &mut Client<Compat<TcpStream>>,
    request: CatalogRequest,
) -> Result<Vec<String>> {
    let stream = match request {
        CatalogRequest::Databases => connection.query(
            "SELECT name FROM sys.databases WHERE state = 0 AND HAS_DBACCESS(name) = 1 ORDER BY name",
            &[],
        ).await,
        CatalogRequest::Schemas { .. } => connection.query(
            "SELECT s.name FROM sys.schemas s WHERE s.name IN ('dbo', 'guest')
             OR s.schema_id BETWEEN 5 AND 16383
             OR EXISTS (SELECT 1 FROM sys.objects o WHERE o.schema_id = s.schema_id AND o.is_ms_shipped = 0)
             ORDER BY s.name",
            &[],
        ).await,
        CatalogRequest::Objects { schema: Some(schema), kind, .. } => {
            let codes = match kind {
                ObjectKind::Table => "|U|",
                ObjectKind::View => "|V|",
                ObjectKind::Procedure => "|P|PC|",
                ObjectKind::Function => "|FN|IF|TF|FS|FT|AF|",
                _ => return Err(invalid_scope()),
            };
            connection.query(
                "SELECT o.name FROM sys.objects o JOIN sys.schemas s ON s.schema_id = o.schema_id
                 WHERE s.name = @P1 AND o.is_ms_shipped = 0
                 AND CHARINDEX('|' + RTRIM(o.type) + '|', @P2) > 0 ORDER BY o.name",
                &[&schema, &codes],
            ).await
        }
        _ => return Err(invalid_scope()),
    }.map_err(tds_error)?;

    let rows = stream.into_first_result().await.map_err(tds_error)?;
    rows.into_iter()
        .map(|row| {
            row.try_get::<&str, _>(0)
                .map_err(tds_error)?
                .map(str::to_owned)
                .ok_or_else(|| AppError::new(ErrorKind::Database, "数据库返回了空对象名称"))
        })
        .collect()
}
