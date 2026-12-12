use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

pub type Result<T> = std::result::Result<T, AppError>;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub kind: ErrorKind,
    pub message: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ErrorKind {
    Validation,
    Network,
    Authentication,
    Permission,
    Tls,
    UntrustedCertificate,
    Timeout,
    Cancelled,
    Disconnected,
    Storage,
    Credential,
    Database,
}

impl AppError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "操作已取消")
    }

    pub fn timeout() -> Self {
        Self::new(ErrorKind::Timeout, "数据库操作超时")
    }

    pub fn disconnected() -> Self {
        Self::new(ErrorKind::Disconnected, "连接已断开")
    }

    pub fn redact(mut self, secret: &str) -> Self {
        if !secret.is_empty() {
            self.message = self.message.replace(secret, "[已隐藏]");
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Engine {
    Mysql,
    SqlServer,
    Postgres,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TlsMode {
    Verify,
    TrustServerCertificate,
    Disabled,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionConfig {
    pub name: String,
    pub engine: Engine,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub database: String,
    pub charset: String,
    pub timeout_seconds: u16,
    pub tls: TlsMode,
    #[serde(default)]
    pub ca_certificate: String,
    #[serde(default)]
    pub client_certificate: String,
    #[serde(default)]
    pub client_key: String,
    #[serde(default)]
    pub ssh: Option<crate::tunnel::Ssh>,
    pub group: String,
}

impl ConnectionConfig {
    pub fn validate(&mut self) -> Result<()> {
        self.name = self.name.trim().to_owned();
        self.host = self.host.trim().to_owned();
        self.group = self.group.trim().to_owned();
        self.database = self.database.trim().to_owned();
        if self.name.is_empty() || self.host.is_empty() || self.user.trim().is_empty() {
            return Err(AppError::new(
                ErrorKind::Validation,
                "请填写连接名称、主机及用户名",
            ));
        }
        if self.port == 0 || !(1..=120).contains(&self.timeout_seconds) {
            return Err(AppError::new(
                ErrorKind::Validation,
                "端口应为 1–65535，超时应为 1–120 秒",
            ));
        }
        let charset = match self.engine {
            Engine::Mysql => "utf8mb4",
            Engine::Postgres => "UTF8",
            Engine::SqlServer => "Unicode",
        };
        if !self.charset.eq_ignore_ascii_case(charset) {
            return Err(AppError::new(
                ErrorKind::Validation,
                format!("此数据库连接使用 {charset} 字符集"),
            ));
        }
        if let Some(ssh) = &self.ssh {
            ssh.validate(&self.host)?;
        }
        self.validate_tls()
    }

    pub fn validate_tls(&self) -> Result<()> {
        if matches!(self.tls, TlsMode::Verify)
            && self.engine != Engine::SqlServer
            && (self.client_certificate.is_empty() != self.client_key.is_empty())
        {
            return Err(AppError::new(
                ErrorKind::Validation,
                "客户端证书与私钥路径需要同时填写",
            ));
        }
        if matches!(self.tls, TlsMode::TrustServerCertificate) && self.engine != Engine::SqlServer {
            return Err(AppError::new(
                ErrorKind::Validation,
                "信任服务器证书模式仅适用于 SQL Server",
            ));
        }
        Ok(())
    }

    pub fn initial_database(&self) -> &str {
        if !self.database.is_empty() {
            return &self.database;
        }
        match self.engine {
            Engine::Mysql => "",
            Engine::SqlServer => "master",
            Engine::Postgres => "postgres",
        }
    }
    pub fn custom_ca(&self) -> Option<&str> {
        let file = self.ca_certificate.trim();
        (matches!(self.tls, TlsMode::Verify) && !file.is_empty()).then_some(file)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: Uuid,
    #[serde(flatten)]
    pub config: ConnectionConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<Uuid>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicProfile {
    pub id: Uuid,
    #[serde(flatten)]
    pub config: ConnectionConfig,
    pub has_password: bool,
}

impl From<&Profile> for PublicProfile {
    fn from(profile: &Profile) -> Self {
        Self {
            id: profile.id,
            config: profile.config.clone(),
            has_password: profile.credential_id.is_some(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionDraft {
    pub id: Option<Uuid>,
    pub config: ConnectionConfig,
    pub password: Option<Zeroizing<String>>,
    pub save_password: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub theme: Theme,
    pub sidebar_width: u16,
    #[serde(default)]
    pub favorite_tables: Vec<FavoriteTable>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteTable {
    pub profile_id: Uuid,
    pub database: String,
    pub schema: Option<String>,
    pub name: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            sidebar_width: 264,
            favorite_tables: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ObjectKind {
    Table,
    View,
    MaterializedView,
    Procedure,
    Function,
    Event,
    Sequence,
}

impl Engine {
    pub fn object_kinds(self) -> &'static [ObjectKind] {
        use ObjectKind::*;
        match self {
            Self::Mysql => &[Table, View, Function, Procedure, Event],
            Self::SqlServer => &[Table, View, Procedure, Function],
            Self::Postgres => &[Table, View, MaterializedView, Function, Sequence],
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(tag = "level", rename_all = "camelCase")]
pub enum CatalogRequest {
    Databases,
    Schemas {
        database: String,
    },
    Objects {
        database: String,
        schema: Option<String>,
        kind: ObjectKind,
    },
}
