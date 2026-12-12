use std::{
    collections::HashMap,
    future::Future,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    dataset::{self, GridOptions, Relation, TablePage},
    driver::Driver,
    export::{self, ExportResult, ExportTarget},
    metadata::{self, QueryObject},
    model::{AppError, CatalogRequest, ConnectionConfig, Engine, ErrorKind, Result},
    query::{self, QueryResult},
    row_edit::{self, RowEdit},
};

#[derive(Default)]
pub struct TaskRegistry(Mutex<HashMap<Uuid, CancellationToken>>);

pub struct Task<'a> {
    registry: &'a TaskRegistry,
    id: Uuid,
    pub cancel: CancellationToken,
}

impl TaskRegistry {
    pub fn start(&self, id: Uuid) -> Result<Task<'_>> {
        let mut tasks = lock(&self.0);
        if tasks.contains_key(&id) {
            return Err(AppError::new(ErrorKind::Validation, "任务已存在"));
        }
        let cancel = CancellationToken::new();
        tasks.insert(id, cancel.clone());
        Ok(Task {
            registry: self,
            id,
            cancel,
        })
    }

    pub fn cancel(&self, id: Uuid) {
        if let Some(task) = lock(&self.0).get(&id) {
            task.cancel();
        }
    }
}

impl Drop for Task<'_> {
    fn drop(&mut self) {
        lock(&self.registry.0).remove(&self.id);
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

pub async fn limited<T>(
    cancel: &CancellationToken,
    seconds: u16,
    work: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(AppError::cancelled()),
        result = tokio::time::timeout(Duration::from_secs(seconds.into()), work) =>
            result.map_err(|_| AppError::timeout())?,
    }
}

enum Entry {
    Opening(Uuid, CancellationToken),
    Ready(Arc<Session>),
}

#[derive(Default)]
pub struct Sessions(Mutex<HashMap<Uuid, Entry>>);

impl Sessions {
    pub fn begin(&self, id: Uuid, attempt: Uuid, cancel: &CancellationToken) -> Result<()> {
        let mut sessions = lock(&self.0);
        if sessions.contains_key(&id) {
            return Err(AppError::new(ErrorKind::Validation, "此连接正在使用中"));
        }
        sessions.insert(id, Entry::Opening(attempt, cancel.clone()));
        Ok(())
    }

    pub fn complete(&self, id: Uuid, attempt: Uuid, result: Result<Session>) -> Result<()> {
        let mut sessions = lock(&self.0);
        let Some(Entry::Opening(current, cancel)) = sessions.get(&id) else {
            return Err(AppError::cancelled());
        };
        if *current != attempt {
            return Err(AppError::cancelled());
        }
        let cancelled = cancel.is_cancelled();
        sessions.remove(&id);
        if cancelled {
            return Err(AppError::cancelled());
        }
        let session = Arc::new(result?);
        session.keep_alive();
        sessions.insert(id, Entry::Ready(session));
        Ok(())
    }

    pub fn ready(&self, id: Uuid) -> Result<Arc<Session>> {
        match lock(&self.0).get(&id) {
            Some(Entry::Ready(session)) => Ok(session.clone()),
            _ => Err(AppError::disconnected()),
        }
    }

    pub fn online_ids(&self) -> Vec<Uuid> {
        lock(&self.0)
            .iter()
            .filter_map(|(id, entry)| matches!(entry, Entry::Ready(_)).then_some(*id))
            .collect()
    }

    pub fn close(&self, id: Uuid) {
        if let Some(entry) = lock(&self.0).remove(&id) {
            match entry {
                Entry::Opening(_, token) => token.cancel(),
                Entry::Ready(session) => session.cancel.cancel(),
            }
        }
    }
}

struct Handles {
    root: Option<Driver>,
    scoped: Option<(String, Driver)>,
}

pub struct Session {
    _tunnel: Option<crate::tunnel::Tunnel>,
    config: ConnectionConfig,
    password: Zeroizing<String>,
    cancel: CancellationToken,
    handles: AsyncMutex<Handles>,
}

impl Session {
    pub fn engine(&self) -> Engine {
        self.config.engine
    }

    pub async fn query(
        &self,
        database: &str,
        script: &str,
        cancel: &CancellationToken,
    ) -> Result<QueryResult> {
        self.query_mode(database, script, cancel, false, &[]).await
    }

    pub async fn query_plan(
        &self,
        database: &str,
        script: &str,
        cancel: &CancellationToken,
    ) -> Result<QueryResult> {
        self.query_mode(database, script, cancel, true, &[]).await
    }

    pub async fn query_mode(
        &self,
        database: &str,
        script: &str,
        cancel: &CancellationToken,
        plan: bool,
        values: &[String],
    ) -> Result<QueryResult> {
        dataset::validate_name(database)?;
        let work = async {
            let mut driver = limited(
                cancel,
                self.config.timeout_seconds,
                Driver::connect(&self.config, database, &self.password),
            )
            .await?;
            let mut result = if plan {
                query::plan(&mut driver, script).await?
            } else {
                query::run_bound(&mut driver, script, values).await?
            };
            result.error = result.error.map(|error| error.redact(&self.password));
            Ok::<_, AppError>(result)
        };
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(AppError::disconnected()),
            _ = cancel.cancelled() => Err(AppError::cancelled()),
            result = work => result.map_err(|error| error.redact(&self.password)),
        }
    }

    pub async fn table_info(
        &self,
        database: &str,
        schema: Option<&str>,
    ) -> Result<Vec<metadata::TableInfo>> {
        dataset::validate_name(database)?;
        let namespace = schema.unwrap_or(database);
        dataset::validate_name(namespace)?;
        limited(&self.cancel, self.config.timeout_seconds, async {
            let mut driver = Driver::connect(&self.config, database, &self.password).await?;
            metadata::table_info(&mut driver, self.config.engine, namespace).await
        })
        .await
        .map_err(|error| error.redact(&self.password))
    }

    pub async fn inspect(&self, table: &Relation, kind: &str) -> Result<Vec<dataset::TextRow>> {
        table.validate(self.config.engine)?;
        limited(&self.cancel, self.config.timeout_seconds, async {
            let mut driver = Driver::connect(&self.config, &table.database, &self.password).await?;
            crate::design::inspect(&mut driver, self.config.engine, table, kind).await
        })
        .await
        .map_err(|error| error.redact(&self.password))
    }

    pub async fn structure(&self, table: &Relation) -> Result<Vec<dataset::Field>> {
        table.validate(self.config.engine)?;
        limited(&self.cancel, self.config.timeout_seconds, async {
            let mut driver = Driver::connect(&self.config, &table.database, &self.password).await?;
            dataset::read_structure(&mut driver, self.config.engine, table).await
        })
        .await
        .map_err(|error| error.redact(&self.password))
    }

    pub async fn indexes(&self, table: &Relation) -> Result<Vec<metadata::IndexColumn>> {
        table.validate(self.config.engine)?;
        limited(&self.cancel, self.config.timeout_seconds, async {
            let mut driver = Driver::connect(&self.config, &table.database, &self.password).await?;
            metadata::indexes(&mut driver, self.config.engine, table).await
        })
        .await
        .map_err(|error| error.redact(&self.password))
    }

    pub async fn view_definition(&self, view: &Relation) -> Result<String> {
        view.validate(self.config.engine)?;
        limited(&self.cancel, self.config.timeout_seconds, async {
            let mut driver = Driver::connect(&self.config, &view.database, &self.password).await?;
            metadata::view_definition(&mut driver, self.config.engine, view).await
        })
        .await
        .map_err(|error| error.redact(&self.password))
    }

    pub async fn query_objects(&self, database: &str) -> Result<Vec<QueryObject>> {
        dataset::validate_name(database)?;
        limited(&self.cancel, self.config.timeout_seconds, async {
            let mut driver = Driver::connect(&self.config, database, &self.password).await?;
            metadata::query_objects(&mut driver, self.config.engine, database).await
        })
        .await
        .map_err(|error| error.redact(&self.password))
    }

    pub async fn query_columns(&self, table: &Relation) -> Result<Vec<String>> {
        table.validate(self.config.engine)?;
        limited(&self.cancel, self.config.timeout_seconds, async {
            let mut driver = Driver::connect(&self.config, &table.database, &self.password).await?;
            metadata::query_columns(&mut driver, self.config.engine, table).await
        })
        .await
        .map_err(|error| error.redact(&self.password))
    }

    pub async fn delete_row(
        &self,
        table: &Relation,
        key_columns: Vec<String>,
        key: Vec<String>,
    ) -> Result<()> {
        table.validate(self.config.engine)?;
        limited(&self.cancel, self.config.timeout_seconds, async {
            let mut driver = Driver::connect(&self.config, &table.database, &self.password).await?;
            dataset::delete_row(&mut driver, self.config.engine, table, &key_columns, &key).await
        })
        .await
        .map_err(|error| error.redact(&self.password))
    }

    pub async fn save_row(&self, table: &Relation, edit: &RowEdit) -> Result<()> {
        self.save_rows(table, std::slice::from_ref(edit)).await
    }

    pub async fn save_rows(&self, table: &Relation, edits: &[RowEdit]) -> Result<()> {
        table.validate(self.config.engine)?;
        limited(&self.cancel, self.config.timeout_seconds, async {
            let mut driver = Driver::connect(&self.config, &table.database, &self.password).await?;
            row_edit::save(&mut driver, self.config.engine, table, edits).await
        })
        .await
        .map_err(|error| error.redact(&self.password))
    }

    #[cfg(test)]
    pub async fn page(&self, table: &Relation, page: u32, size: u16) -> Result<TablePage> {
        self.grid(table, page, size, None).await
    }

    pub async fn grid(
        &self,
        table: &Relation,
        page: u32,
        size: u16,
        options: Option<&GridOptions>,
    ) -> Result<TablePage> {
        table.validate(self.config.engine)?;
        limited(&self.cancel, self.config.timeout_seconds, async {
            let mut driver = Driver::connect(&self.config, &table.database, &self.password).await?;
            match options {
                Some(options) => {
                    dataset::read_grid(&mut driver, self.config.engine, table, page, size, options)
                        .await
                }
                None => {
                    dataset::read_page(&mut driver, self.config.engine, table, page, size).await
                }
            }
        })
        .await
        .map_err(|error| error.redact(&self.password))
    }

    pub async fn restore(
        &self,
        path: &Path,
        database: &str,
        create: bool,
        cancel: &CancellationToken,
        report: impl Fn(crate::restore::Progress) + Send + Sync,
    ) -> Result<crate::restore::Progress> {
        if self.engine() != Engine::Mysql {
            return Err(dataset::invalid("仅支持 MySQL 整库导入"));
        }
        let seconds = self.config.timeout_seconds;
        let work = async {
            let mut driver = limited(
                cancel,
                seconds,
                Driver::connect(
                    &self.config,
                    if create { "" } else { database },
                    &self.password,
                ),
            )
            .await?;
            crate::restore::run(&mut driver, path, database, create, cancel, seconds, report).await
        };
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(AppError::disconnected()),
            _ = cancel.cancelled() => Err(AppError::cancelled()),
            result = work => result.map_err(|error| error.redact(&self.password)),
        }
    }

    pub async fn export(
        &self,
        target: &ExportTarget,
        path: &Path,
        cancel: &CancellationToken,
        progress: impl Fn(export::ExportProgress) + Send + Sync,
    ) -> Result<ExportResult> {
        target.validate(self.config.engine)?;
        let work = async {
            let mut driver = limited(
                cancel,
                self.config.timeout_seconds,
                Driver::connect(&self.config, &target.database, &self.password),
            )
            .await?;
            export::write_sql(&mut driver, self.config.engine, target, path, progress).await
        };
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(AppError::disconnected()),
            _ = cancel.cancelled() => Err(AppError::cancelled()),
            result = work => result.map_err(|error| error.redact(&self.password)),
        }
    }

    pub async fn copy_tables(
        &self,
        target: &Session,
        request: crate::table_copy::Request,
        cancel: &CancellationToken,
    ) -> Result<u64> {
        request.validate(self.engine(), target.engine(), std::ptr::eq(self, target))?;
        let work = async {
            let mut source = self.copy_driver(&request.database).await?;
            let mut destination = target.copy_driver(&request.target_database).await?;
            request
                .run(self.engine(), &mut source, &mut destination)
                .await
        };
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(AppError::disconnected()),
            _ = target.cancel.cancelled() => Err(AppError::disconnected()),
            _ = cancel.cancelled() => Err(AppError::cancelled()),
            result = work => result.map_err(|error| error.redact(&self.password).redact(&target.password)),
        }
    }

    async fn copy_driver(&self, database: &str) -> Result<Driver> {
        limited(
            &self.cancel,
            self.config.timeout_seconds,
            Driver::connect(&self.config, database, &self.password),
        )
        .await
    }

    pub async fn table_ddl(&self, table: &Relation) -> Result<String> {
        table.validate(self.config.engine)?;
        limited(&self.cancel, self.config.timeout_seconds, async {
            let mut driver = Driver::connect(&self.config, &table.database, &self.password).await?;
            export::table_ddl(&mut driver, self.config.engine, table).await
        })
        .await
        .map_err(|error| error.redact(&self.password))
    }

    pub async fn export_csv(
        &self,
        table: &Relation,
        options: &GridOptions,
        path: &Path,
        cancel: &CancellationToken,
    ) -> Result<ExportResult> {
        table.validate(self.config.engine)?;
        let work = async {
            let mut driver = limited(
                cancel,
                self.config.timeout_seconds,
                Driver::connect(&self.config, &table.database, &self.password),
            )
            .await?;
            export::write_table_csv(&mut driver, self.config.engine, table, options, path).await
        };
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(AppError::disconnected()),
            _ = cancel.cancelled() => Err(AppError::cancelled()),
            result = work => result.map_err(|error| error.redact(&self.password)),
        }
    }

    fn keep_alive(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let cancel = self.cancel.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_secs(60)) => {}
                }
                let Some(session) = weak.upgrade() else { break };
                let Ok(mut handles) = session.handles.try_lock() else {
                    continue;
                };
                let result = limited(&cancel, session.config.timeout_seconds, async {
                    if let Some(driver) = &mut handles.root {
                        driver.ping().await?;
                    }
                    if let Some((_, driver)) = &mut handles.scoped {
                        driver.ping().await?;
                    }
                    Ok(())
                })
                .await;
                if result.is_err() {
                    handles.root = None;
                    handles.scoped = None;
                }
            }
        });
    }

    pub async fn open(mut config: ConnectionConfig, password: Zeroizing<String>) -> Result<Self> {
        let tunnel = crate::tunnel::start(&mut config).await?;
        let root = Driver::connect(&config, config.initial_database(), &password).await?;
        Ok(Self {
            _tunnel: tunnel,
            config,
            password,
            cancel: CancellationToken::new(),
            handles: AsyncMutex::new(Handles {
                root: Some(root),
                scoped: None,
            }),
        })
    }

    pub async fn catalog(&self, request: CatalogRequest) -> Result<Vec<String>> {
        let database = match &request {
            CatalogRequest::Databases => self.config.initial_database(),
            CatalogRequest::Schemas { database } | CatalogRequest::Objects { database, .. } => {
                database
            }
        };
        if let CatalogRequest::Objects { kind, .. } = &request {
            if !self.config.engine.object_kinds().contains(kind) {
                return Err(AppError::new(
                    ErrorKind::Validation,
                    "当前数据库不支持此对象类型",
                ));
            }
        }
        let scoped =
            self.config.engine != Engine::Mysql && database != self.config.initial_database();
        let mut handles = tokio::select! {
            biased;
            _ = self.cancel.cancelled() => return Err(AppError::disconnected()),
            handles = self.handles.lock() => handles,
        };
        let result = limited(&self.cancel, self.config.timeout_seconds, async {
            let mut result = self
                .catalog_once(&mut handles, scoped, database, request.clone())
                .await;
            if matches!(&result, Err(error) if error.kind == ErrorKind::Network) {
                Self::invalidate(&mut handles, scoped);
                result = self
                    .catalog_once(&mut handles, scoped, database, request.clone())
                    .await;
            }
            result
        })
        .await;
        if matches!(&result, Err(error) if matches!(error.kind, ErrorKind::Timeout | ErrorKind::Network))
        {
            Self::invalidate(&mut handles, scoped);
        }
        result.map_err(|error| error.redact(&self.password))
    }

    fn invalidate(handles: &mut Handles, scoped: bool) {
        if scoped {
            handles.scoped = None;
        } else {
            handles.root = None;
        }
    }

    async fn catalog_once(
        &self,
        handles: &mut Handles,
        scoped: bool,
        database: &str,
        request: CatalogRequest,
    ) -> Result<Vec<String>> {
        let driver = if scoped {
            if handles
                .scoped
                .as_ref()
                .is_none_or(|(current, _)| current != database)
            {
                let connection = Driver::connect(&self.config, database, &self.password).await?;
                handles.scoped = Some((database.to_owned(), connection));
            }
            &mut handles
                .scoped
                .as_mut()
                .expect("scoped connection initialized")
                .1
        } else {
            if handles.root.is_none() {
                handles.root = Some(
                    Driver::connect(&self.config, self.config.initial_database(), &self.password)
                        .await?,
                );
            }
            handles.root.as_mut().expect("root connection initialized")
        };
        driver.catalog(request).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancels_pending_task_and_removes_its_registration() {
        let tasks = TaskRegistry::default();
        let id = Uuid::new_v4();
        let task = tasks.start(id).unwrap();
        assert!(tasks.start(id).is_err());
        tasks.cancel(id);
        let result: Result<()> = limited(&task.cancel, 5, std::future::pending()).await;
        assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
        drop(task);
        assert!(tasks.start(id).is_ok());
    }
}
