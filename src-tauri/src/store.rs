use std::{fs, io::Write, path::PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::model::{
    AppError, ConnectionDraft, ErrorKind, Profile, PublicProfile, Result, Settings,
};

const FORMAT_VERSION: u16 = 1;
#[cfg(windows)]
const CREDENTIAL_SERVICE: &str = "DataPilot/com.datapilot.desktop";

#[derive(Clone, Deserialize, Serialize)]
struct FileData {
    version: u16,
    profiles: Vec<Profile>,
    settings: Settings,
}

impl Default for FileData {
    fn default() -> Self {
        Self {
            version: FORMAT_VERSION,
            profiles: Vec::new(),
            settings: Settings::default(),
        }
    }
}

pub struct Store {
    path: PathBuf,
    data: FileData,
}

fn store_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(ErrorKind::Storage, error.to_string())
}

impl Store {
    pub fn open(folder: PathBuf) -> Result<Self> {
        fs::create_dir_all(&folder).map_err(store_error)?;
        let path = folder.join("workspace.json");
        let data = match fs::read(&path) {
            Ok(content) => serde_json::from_slice::<FileData>(&content).map_err(store_error)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => FileData::default(),
            Err(error) => return Err(store_error(error)),
        };
        if data.version != FORMAT_VERSION {
            return Err(store_error("无法读取此版本的工作区配置"));
        }
        Ok(Self { path, data })
    }

    fn commit(&mut self, data: FileData) -> Result<()> {
        let folder = self
            .path
            .parent()
            .ok_or_else(|| store_error("配置目录无效"))?;
        let mut file = tempfile::NamedTempFile::new_in(folder).map_err(store_error)?;
        serde_json::to_writer_pretty(&mut file, &data).map_err(store_error)?;
        file.write_all(b"\n").map_err(store_error)?;
        file.as_file().sync_all().map_err(store_error)?;
        file.persist(&self.path).map_err(store_error)?;
        self.data = data;
        Ok(())
    }

    pub fn profiles(&self) -> Vec<PublicProfile> {
        self.data.profiles.iter().map(PublicProfile::from).collect()
    }

    pub fn settings(&self) -> Settings {
        self.data.settings.clone()
    }

    pub fn set_settings(&mut self, mut settings: Settings) -> Result<Settings> {
        settings.sidebar_width = settings.sidebar_width.clamp(196, 460);
        let mut seen = std::collections::HashSet::new();
        settings.favorite_tables.retain(|item| {
            self.profile(item.profile_id).is_ok_and(|profile| {
                crate::dataset::Relation {
                    database: item.database.clone(),
                    schema: item.schema.clone(),
                    name: item.name.clone(),
                }
                .validate(profile.config.engine)
                .is_ok()
            }) && seen.insert(item.clone())
        });
        settings.favorite_tables.truncate(200);
        let mut data = self.data.clone();
        data.settings = settings.clone();
        self.commit(data)?;
        Ok(settings)
    }

    pub fn profile(&self, id: Uuid) -> Result<&Profile> {
        self.data
            .profiles
            .iter()
            .find(|item| item.id == id)
            .ok_or_else(|| AppError::new(ErrorKind::Validation, "找不到此连接配置"))
    }

    pub fn save(&mut self, mut draft: ConnectionDraft) -> Result<PublicProfile> {
        draft.config.validate()?;
        let previous = draft.id.map(|id| self.profile(id)).transpose()?;
        let old_credential = previous.and_then(|profile| profile.credential_id);
        let mut credential_id = None;

        if draft.save_password {
            if let Some(password) = draft.password.as_deref() {
                let id = Uuid::new_v4();
                write_credential(id, password)?;
                credential_id = Some(id);
            } else {
                credential_id = old_credential;
            }
        }

        let profile = Profile {
            id: draft.id.unwrap_or_else(Uuid::new_v4),
            config: draft.config,
            credential_id,
        };
        let mut data = self.data.clone();
        if let Some(item) = data.profiles.iter_mut().find(|item| item.id == profile.id) {
            *item = profile.clone();
        } else {
            data.profiles.push(profile.clone());
        }

        if let Err(error) = self.commit(data) {
            if credential_id != old_credential {
                remove_credential(credential_id);
            }
            return Err(error);
        }
        if old_credential != credential_id {
            remove_credential(old_credential);
        }
        Ok(PublicProfile::from(&profile))
    }

    pub fn duplicate(&mut self, id: Uuid) -> Result<PublicProfile> {
        let profile = self.profile(id)?;
        let mut config = profile.config.clone();
        config.name.push_str("（副本）");
        self.save(ConnectionDraft {
            id: None,
            config,
            password: None,
            save_password: false,
        })
    }

    pub fn remove(&mut self, id: Uuid) -> Result<()> {
        let credential = self.profile(id)?.credential_id;
        let mut data = self.data.clone();
        data.profiles.retain(|profile| profile.id != id);
        data.settings
            .favorite_tables
            .retain(|item| item.profile_id != id);
        self.commit(data)?;
        remove_credential(credential);
        Ok(())
    }

    pub fn reorder(&mut self, order: Vec<Uuid>, moved: Uuid, group: String) -> Result<()> {
        self.profile(moved)?;
        let mut data = self.data.clone();
        if order.len() != data.profiles.len() {
            return Err(AppError::new(
                ErrorKind::Validation,
                "连接顺序已变化，请刷新后重试",
            ));
        }
        let mut profiles = Vec::with_capacity(order.len());
        for id in order {
            let index = data
                .profiles
                .iter()
                .position(|profile| profile.id == id)
                .ok_or_else(|| AppError::new(ErrorKind::Validation, "连接顺序无效"))?;
            let mut profile = data.profiles.remove(index);
            if id == moved {
                profile.config.group = group.trim().to_owned();
            }
            profiles.push(profile);
        }
        data.profiles = profiles;
        self.commit(data)
    }
}

pub fn password(
    profile: Option<&Profile>,
    supplied: Option<Zeroizing<String>>,
) -> Result<Zeroizing<String>> {
    if let Some(password) = supplied {
        return Ok(password);
    }
    match profile.and_then(|profile| profile.credential_id) {
        Some(id) => read_credential(id),
        None => Ok(Zeroizing::new(String::new())),
    }
}

#[cfg(windows)]
fn credential(id: Uuid) -> Result<keyring::Entry> {
    keyring::Entry::new(CREDENTIAL_SERVICE, &id.to_string()).map_err(credential_error)
}

#[cfg(windows)]
fn credential_error(_: keyring::Error) -> AppError {
    AppError::new(
        ErrorKind::Credential,
        "无法访问 Windows 凭据，请重新输入密码或检查凭据管理器",
    )
}

#[cfg(windows)]
fn write_credential(id: Uuid, password: &str) -> Result<()> {
    credential(id)?
        .set_password(password)
        .map_err(credential_error)
}

#[cfg(windows)]
fn read_credential(id: Uuid) -> Result<Zeroizing<String>> {
    credential(id)?
        .get_password()
        .map(Zeroizing::new)
        .map_err(credential_error)
}

#[cfg(windows)]
fn remove_credential(id: Option<Uuid>) {
    if let Some(entry) = id.and_then(|id| credential(id).ok()) {
        let _ = entry.delete_credential();
    }
}

#[cfg(not(windows))]
fn write_credential(_: Uuid, _: &str) -> Result<()> {
    Err(AppError::new(ErrorKind::Credential, "此平台未启用凭据存储"))
}

#[cfg(not(windows))]
fn read_credential(_: Uuid) -> Result<Zeroizing<String>> {
    Err(AppError::new(ErrorKind::Credential, "此平台未启用凭据存储"))
}

#[cfg(not(windows))]
fn remove_credential(_: Option<Uuid>) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ConnectionConfig, Engine, TlsMode};

    fn draft() -> ConnectionDraft {
        ConnectionDraft {
            id: None,
            config: ConnectionConfig {
                name: " 测试 ".into(),
                engine: Engine::Postgres,
                host: "localhost".into(),
                port: 5432,
                user: "pilot".into(),
                database: String::new(),
                charset: "UTF8".into(),
                timeout_seconds: 5,
                tls: TlsMode::Verify,
                ssh: None,
                client_certificate: String::new(),
                client_key: String::new(),
                ca_certificate: String::new(),
                group: String::new(),
            },
            password: Some(Zeroizing::new("only-in-memory".into())),
            save_password: false,
        }
    }

    #[test]
    fn persists_profiles_order_and_groups_without_password() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(folder.path().into()).unwrap();
        let first = store.save(draft()).unwrap();
        let second = store.duplicate(first.id).unwrap();
        assert!(store
            .reorder(vec![first.id, first.id], first.id, "坏顺序".into())
            .is_err());
        store
            .reorder(vec![second.id, first.id], second.id, "本地".into())
            .unwrap();
        store
            .set_settings(Settings {
                sidebar_width: 350,
                favorite_tables: vec![crate::model::FavoriteTable {
                    profile_id: first.id,
                    database: "pilot_lab".into(),
                    schema: Some("public".into()),
                    name: "常用表".into(),
                }],
                ..Settings::default()
            })
            .unwrap();

        let loaded = Store::open(folder.path().into()).unwrap();
        assert_eq!(loaded.profiles()[0].id, second.id);
        assert_eq!(loaded.profiles()[0].config.group, "本地");
        assert_eq!(loaded.profiles()[1].config.name, "测试");
        assert_eq!(loaded.settings().sidebar_width, 350);
        assert_eq!(loaded.settings().favorite_tables[0].name, "常用表");
        assert!(!fs::read_to_string(loaded.path)
            .unwrap()
            .contains("only-in-memory"));
    }

    #[cfg(windows)]
    #[test]
    fn stores_and_removes_windows_credential() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(folder.path().into()).unwrap();
        let mut input = draft();
        input.save_password = true;
        let saved = store.save(input).unwrap();
        let profile = store.profile(saved.id).unwrap();
        let credential_id = profile.credential_id.unwrap();
        let recovered = password(Some(profile), None).unwrap();
        store.remove(saved.id).unwrap();
        assert_eq!(recovered.as_str(), "only-in-memory");
        assert!(matches!(
            credential(credential_id).unwrap().get_password(),
            Err(keyring::Error::NoEntry)
        ));
        assert!(!fs::read_to_string(store.path)
            .unwrap()
            .contains("only-in-memory"));
    }
}
