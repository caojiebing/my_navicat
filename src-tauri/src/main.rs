#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod batches;
mod dataset;
mod design;
mod driver;
mod export;
#[cfg(test)]
mod live_tests;
mod metadata;
mod model;
mod query;
mod query_library;
mod restore;
mod row_edit;
mod row_sql;
mod session;
mod store;
mod table_copy;
mod tunnel;
mod visual;

use std::{io::Read, path::PathBuf, sync::Mutex};
use tauri::{ipc::JavaScriptChannelId, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;
use zeroize::Zeroizing;

use dataset::{Relation, TablePage};
use export::{ExportProgress, ExportResult, ExportTarget};
use model::{CatalogRequest, ConnectionDraft, PublicProfile, Result, Settings};
use session::{limited, lock, Session, Sessions, TaskRegistry};
use store::{password, Store};

struct Workspace {
    folder: PathBuf,
    restore_files: Mutex<std::collections::HashMap<String, (Uuid, PathBuf)>>,
    copies: Mutex<std::collections::HashMap<String, serde_json::Value>>,
    csv: Mutex<std::collections::HashMap<Uuid, std::sync::Arc<Mutex<std::fs::File>>>>,
    store: Mutex<Store>,
    sessions: Sessions,
    tasks: TaskRegistry,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    profiles: Vec<PublicProfile>,
    settings: Settings,
    portable: bool,
    online_ids: Vec<Uuid>,
}

#[tauri::command]
fn load_workspace(state: State<Workspace>) -> Bootstrap {
    let store = lock(&state.store);
    Bootstrap {
        profiles: store.profiles(),
        settings: store.settings(),
        portable: portable_folder().is_some(),
        online_ids: state.sessions.online_ids(),
    }
}

#[tauri::command]
async fn save_profile(
    state: State<'_, Workspace>,
    draft: ConnectionDraft,
) -> Result<PublicProfile> {
    let edit = draft.id;
    let mut store = lock(&state.store);
    let saved = store.save(draft)?;
    if let Some(id) = edit {
        state.sessions.close(id);
    }
    Ok(saved)
}

#[tauri::command]
async fn copy_profile(state: State<'_, Workspace>, id: Uuid) -> Result<PublicProfile> {
    lock(&state.store).duplicate(id)
}

#[tauri::command]
async fn remove_profile(state: State<'_, Workspace>, id: Uuid) -> Result<()> {
    let mut store = lock(&state.store);
    store.remove(id)?;
    state.sessions.close(id);
    Ok(())
}

#[tauri::command]
async fn reorder_profiles(
    state: State<'_, Workspace>,
    order: Vec<Uuid>,
    moved: Uuid,
    group: String,
) -> Result<Vec<PublicProfile>> {
    let mut store = lock(&state.store);
    store.reorder(order, moved, group)?;
    Ok(store.profiles())
}

#[tauri::command]
async fn save_settings(state: State<'_, Workspace>, settings: Settings) -> Result<Settings> {
    lock(&state.store).set_settings(settings)
}

#[tauri::command]
async fn test_connection(
    state: State<'_, Workspace>,
    request_id: Uuid,
    mut draft: ConnectionDraft,
) -> Result<()> {
    let task = state.tasks.start(request_id)?;
    draft.config.validate()?;
    let credentials = {
        let store = lock(&state.store);
        let profile = draft.id.map(|id| store.profile(id)).transpose()?;
        password(profile, draft.password)?
    };
    let seconds = draft.config.timeout_seconds;
    limited(
        &task.cancel,
        seconds,
        Session::open(draft.config, credentials),
    )
    .await?;
    Ok(())
}

#[tauri::command]
async fn open_connection(
    state: State<'_, Workspace>,
    request_id: Uuid,
    id: Uuid,
    input: Option<Zeroizing<String>>,
) -> Result<()> {
    let task = state.tasks.start(request_id)?;
    let (config, secret) = {
        let store = lock(&state.store);
        let profile = store.profile(id)?;
        let secret = password(Some(profile), input)?;
        state.sessions.begin(id, request_id, &task.cancel)?;
        (profile.config.clone(), secret)
    };
    let seconds = config.timeout_seconds;
    let result = limited(&task.cancel, seconds, Session::open(config, secret)).await;
    state.sessions.complete(id, request_id, result)
}

#[tauri::command]
fn cancel_request(state: State<Workspace>, request_id: Uuid) {
    state.tasks.cancel(request_id);
}

#[tauri::command]
fn close_connection(state: State<Workspace>, id: Uuid) {
    state.sessions.close(id);
}

#[tauri::command]
async fn load_catalog(
    state: State<'_, Workspace>,
    id: Uuid,
    request: CatalogRequest,
) -> Result<Vec<String>> {
    state.sessions.ready(id)?.catalog(request).await
}

#[tauri::command]
async fn load_table_page(
    state: State<'_, Workspace>,
    id: Uuid,
    table: Relation,
    page: u32,
    size: u16,
    options: Option<dataset::GridOptions>,
) -> Result<TablePage> {
    state
        .sessions
        .ready(id)?
        .grid(&table, page, size, options.as_ref())
        .await
}

#[tauri::command]
async fn save_table_rows(
    state: State<'_, Workspace>,
    id: Uuid,
    table: Relation,
    edits: Vec<row_edit::RowEdit>,
) -> Result<()> {
    state.sessions.ready(id)?.save_rows(&table, &edits).await
}

#[tauri::command]
async fn save_table_row(
    state: State<'_, Workspace>,
    id: Uuid,
    table: Relation,
    edit: row_edit::RowEdit,
) -> Result<()> {
    state.sessions.ready(id)?.save_row(&table, &edit).await
}

#[tauri::command]
async fn copy_tables(
    state: State<'_, Workspace>,
    id: Uuid,
    target_id: Uuid,
    request_id: Uuid,
    request: table_copy::Request,
) -> Result<u64> {
    let task = state.tasks.start(request_id)?;
    let source = state.sessions.ready(id)?;
    let target = state.sessions.ready(target_id)?;
    source.copy_tables(&target, request, &task.cancel).await
}

#[tauri::command]
async fn load_table_ddl(state: State<'_, Workspace>, id: Uuid, table: Relation) -> Result<String> {
    state.sessions.ready(id)?.table_ddl(&table).await
}

#[tauri::command]
async fn load_query_library(state: State<'_, Workspace>) -> Result<Option<String>> {
    query_library::read(&state.folder)
}

#[tauri::command]
async fn save_query_library(state: State<'_, Workspace>, value: String) -> Result<()> {
    query_library::write(&state.folder, &value)
}

#[tauri::command]
fn release_query_csv(state: State<Workspace>, id: Uuid) {
    lock(&state.csv).remove(&id);
}

#[tauri::command]
async fn export_full_query(
    window: WebviewWindow,
    state: State<'_, Workspace>,
    id: Uuid,
) -> Result<bool> {
    let file = lock(&state.csv)
        .get(&id)
        .cloned()
        .ok_or_else(|| dataset::invalid("完整结果已释放"))?;
    let Some(path) = pick_save_file(
        &window,
        "导出完整结果",
        "DataPilot-query.csv",
        "CSV 文件",
        "csv",
    )
    .await?
    else {
        return Ok(false);
    };
    tokio::task::spawn_blocking(move || export::copy_result_csv(&path, &mut lock(&file)))
        .await
        .map_err(export::file_error)??;
    Ok(true)
}

#[tauri::command]
async fn run_query(
    state: State<'_, Workspace>,
    id: Uuid,
    request_id: Uuid,
    database: String,
    sql: String,
    plan: Option<bool>,
    parameters: Option<Vec<String>>,
) -> Result<query::QueryResult> {
    let task = state.tasks.start(request_id)?;
    let session = state.sessions.ready(id)?;
    let mut result = if plan.unwrap_or(false) {
        session.query_plan(&database, &sql, &task.cancel).await?
    } else {
        let values = parameters.unwrap_or_default();
        if values.is_empty() {
            session.query(&database, &sql, &task.cancel).await?
        } else {
            session
                .query_mode(&database, &sql, &task.cancel, false, &values)
                .await?
        }
    };
    if result.error.is_none() {
        for set in &mut result.sets {
            if let Some(writer) = set.spool.take() {
                if let Ok(file) = writer.into_inner() {
                    let id = Uuid::new_v4();
                    lock(&state.csv).insert(id, std::sync::Arc::new(Mutex::new(file)));
                    set.csv_id = Some(id);
                }
            }
        }
    }
    Ok(result)
}

#[tauri::command]
async fn inspect_objects(
    state: State<'_, Workspace>,
    id: Uuid,
    table: Relation,
    kind: String,
) -> Result<Vec<dataset::TextRow>> {
    state.sessions.ready(id)?.inspect(&table, &kind).await
}
#[tauri::command]
fn visual_sql(state: State<Workspace>, id: Uuid, design: visual::VisualQuery) -> Result<String> {
    visual::compile(state.sessions.ready(id)?.engine(), design)
}

#[tauri::command]
fn design_sql(
    state: State<Workspace>,
    id: Uuid,
    table: Relation,
    change: design::Design,
) -> Result<String> {
    design::sql(state.sessions.ready(id)?.engine(), &table, change)
}

#[tauri::command]
async fn load_table_info(
    state: State<'_, Workspace>,
    id: Uuid,
    database: String,
    schema: Option<String>,
) -> Result<Vec<metadata::TableInfo>> {
    state
        .sessions
        .ready(id)?
        .table_info(&database, schema.as_deref())
        .await
}

#[tauri::command]
async fn load_structure(
    state: State<'_, Workspace>,
    id: Uuid,
    table: Relation,
) -> Result<Vec<dataset::Field>> {
    state.sessions.ready(id)?.structure(&table).await
}

#[tauri::command]
async fn load_indexes(
    state: State<'_, Workspace>,
    id: Uuid,
    table: Relation,
) -> Result<Vec<metadata::IndexColumn>> {
    state.sessions.ready(id)?.indexes(&table).await
}

#[tauri::command]
async fn load_view_definition(
    state: State<'_, Workspace>,
    id: Uuid,
    view: Relation,
) -> Result<String> {
    state.sessions.ready(id)?.view_definition(&view).await
}

#[tauri::command]
async fn load_query_objects(
    state: State<'_, Workspace>,
    id: Uuid,
    database: String,
) -> Result<Vec<metadata::QueryObject>> {
    state.sessions.ready(id)?.query_objects(&database).await
}

#[tauri::command]
async fn load_query_columns(
    state: State<'_, Workspace>,
    id: Uuid,
    table: Relation,
) -> Result<Vec<String>> {
    state.sessions.ready(id)?.query_columns(&table).await
}

#[tauri::command]
async fn delete_table_row(
    state: State<'_, Workspace>,
    id: Uuid,
    table: Relation,
    key_columns: Vec<String>,
    key: Vec<String>,
) -> Result<()> {
    state
        .sessions
        .ready(id)?
        .delete_row(&table, key_columns, key)
        .await
}

#[tauri::command]
async fn pick_restore_file(
    window: WebviewWindow,
    state: State<'_, Workspace>,
) -> Result<Option<(Uuid, String)>> {
    let Some(path) = pick_sql(&window).await? else {
        return Ok(None);
    };
    let token = Uuid::new_v4();
    let name = path.to_string_lossy().into_owned();
    lock(&state.restore_files).insert(window.label().into(), (token, path));
    Ok(Some((token, name)))
}

#[tauri::command]
async fn restore_database(
    window: WebviewWindow,
    state: State<'_, Workspace>,
    id: Uuid,
    request_id: Uuid,
    token: Uuid,
    database: String,
    create: bool,
    progress: tauri::ipc::Channel<restore::Progress>,
) -> Result<restore::Progress> {
    let path = lock(&state.restore_files)
        .get(window.label())
        .filter(|(key, _)| *key == token)
        .map(|(_, path)| path.clone())
        .ok_or_else(|| dataset::invalid("请重新选择 SQL 文件"))?;
    let task = state.tasks.start(request_id)?;
    state
        .sessions
        .ready(id)?
        .restore(&path, &database, create, &task.cancel, |update| {
            let _ = progress.send(update);
        })
        .await
}

async fn pick_sql(window: &WebviewWindow) -> Result<Option<PathBuf>> {
    let (send, receive) = tokio::sync::oneshot::channel();
    window
        .app_handle()
        .dialog()
        .file()
        .set_parent(window)
        .set_title("打开 SQL 文件")
        .add_filter("SQL 脚本", &["sql"])
        .pick_file(move |path| {
            let _ = send.send(path);
        });
    let storage = |message| model::AppError::new(model::ErrorKind::Storage, message);
    let Some(file) = receive.await.map_err(|error| storage(error.to_string()))? else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|error| storage(error.to_string()))?;
    Ok(Some(path))
}

#[tauri::command]
async fn open_sql_file(window: WebviewWindow) -> Result<Option<String>> {
    let Some(path) = pick_sql(&window).await? else {
        return Ok(None);
    };
    let storage = |message| model::AppError::new(model::ErrorKind::Storage, message);
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|error| storage(error.to_string()))?
        .take((query::MAX_SCRIPT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| storage(error.to_string()))?;
    if bytes.len() > query::MAX_SCRIPT_BYTES {
        return Err(dataset::invalid("SQL 文件上限为 8 MiB"));
    }
    decode_sql_file(&bytes).map(Some)
}

fn decode_sql_file(bytes: &[u8]) -> Result<String> {
    let invalid_encoding = || dataset::invalid("请选择 UTF-8 或带 BOM 的 UTF-16 编码 SQL 文件");
    let text = match bytes {
        [first, second, payload @ ..]
            if (*first, *second) == (0xff, 0xfe) || (*first, *second) == (0xfe, 0xff) =>
        {
            if payload.len() % 2 != 0 {
                return Err(invalid_encoding());
            }
            let words = payload
                .chunks_exact(2)
                .map(|pair| {
                    if *first == 0xff {
                        u16::from_le_bytes([pair[0], pair[1]])
                    } else {
                        u16::from_be_bytes([pair[0], pair[1]])
                    }
                })
                .collect::<Vec<_>>();
            String::from_utf16(&words).map_err(|_| invalid_encoding())?
        }
        _ => {
            let content = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
            std::str::from_utf8(content)
                .map_err(|_| invalid_encoding())?
                .to_owned()
        }
    };
    if text.len() > query::MAX_SCRIPT_BYTES || text.contains('\0') {
        return Err(dataset::invalid("SQL 文件超出大小限制或包含无效字符"));
    }
    Ok(text)
}

#[cfg(test)]
mod sql_file_tests {
    use super::decode_sql_file;

    #[test]
    fn accepts_ssms_utf16_and_utf8_scripts() {
        let sql = "SELECT N'中文';";
        let utf16 = [0xff, 0xfe]
            .into_iter()
            .chain(sql.encode_utf16().flat_map(u16::to_le_bytes))
            .collect::<Vec<_>>();
        assert_eq!(decode_sql_file(&utf16).unwrap(), sql);
        assert_eq!(decode_sql_file(sql.as_bytes()).unwrap(), sql);
    }
}

#[tauri::command]
async fn scheduled_backup(
    state: State<'_, Workspace>,
    id: Uuid,
    database: String,
    request_id: Uuid,
) -> Result<ExportResult> {
    let task = state.tasks.start(request_id)?;
    let session = state.sessions.ready(id)?;
    let target = ExportTarget {
        database,
        table: None,
    };
    target.validate(session.engine())?;
    let folder = state.folder.join("backups");
    std::fs::create_dir_all(&folder).map_err(export::file_error)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(export::file_error)?
        .as_secs();
    let path = folder.join(format!("{stamp}-{}-{}", Uuid::new_v4(), target.filename()));
    session.export(&target, &path, &task.cancel, |_| {}).await
}

#[tauri::command]
async fn export_sql(
    state: State<'_, Workspace>,
    window: WebviewWindow,
    id: Uuid,
    request_id: Uuid,
    target: ExportTarget,
    progress: Option<JavaScriptChannelId>,
) -> Result<Option<ExportResult>> {
    let channel = progress.map(|id| id.channel_on(window.as_ref().clone()));
    let task = state.tasks.start(request_id)?;
    let session = state.sessions.ready(id)?;
    target.validate(session.engine())?;
    let title = if target.table.is_some() {
        "导出表结构和数据"
    } else {
        "导出数据库"
    };
    let Some(path) = pick_save_file(&window, title, &target.filename(), "SQL 脚本", "sql").await?
    else {
        return Ok(None);
    };
    let report = |update| {
        if let Some(channel) = &channel {
            let _ = channel.send(update);
        }
    };
    report(ExportProgress::Preparing);
    session
        .export(&target, &path, &task.cancel, report)
        .await
        .map(Some)
}

async fn pick_save_file(
    window: &WebviewWindow,
    title: &str,
    filename: &str,
    format: &str,
    extension: &str,
) -> Result<Option<PathBuf>> {
    let (send, receive) = tokio::sync::oneshot::channel();
    window
        .app_handle()
        .dialog()
        .file()
        .set_parent(window)
        .set_title(title)
        .set_file_name(filename)
        .add_filter(format, &[extension])
        .save_file(move |path| {
            let _ = send.send(path);
        });
    receive
        .await
        .map_err(export::file_error)?
        .map(|file| file.into_path().map_err(export::file_error))
        .transpose()
}

#[tauri::command]
async fn export_table_csv(
    state: State<'_, Workspace>,
    window: WebviewWindow,
    id: Uuid,
    request_id: Uuid,
    table: Relation,
    options: dataset::GridOptions,
) -> Result<Option<ExportResult>> {
    let task = state.tasks.start(request_id)?;
    let session = state.sessions.ready(id)?;
    table.validate(session.engine())?;
    let filename = ExportTarget {
        database: table.database.clone(),
        table: Some(table.clone()),
    }
    .filename();
    let filename = format!("{}.csv", filename.trim_end_matches(".sql"));
    let Some(path) =
        pick_save_file(&window, "导出表数据 CSV", &filename, "CSV 文件", "csv").await?
    else {
        return Ok(None);
    };
    session
        .export_csv(&table, &options, &path, &task.cancel)
        .await
        .map(Some)
}

#[tauri::command]
async fn export_query_csv(
    window: WebviewWindow,
    columns: Vec<String>,
    rows: Vec<dataset::TextRow>,
) -> Result<bool> {
    let Some(path) = pick_save_file(
        &window,
        "导出查询结果 CSV",
        "DataPilot-query.csv",
        "CSV 文件",
        "csv",
    )
    .await?
    else {
        return Ok(false);
    };
    tokio::task::spawn_blocking(move || export::write_result_csv(&path, &columns, &rows))
        .await
        .map_err(export::file_error)??;
    Ok(true)
}

#[tauri::command]
async fn save_data_file(window: WebviewWindow, request: tauri::ipc::Request<'_>) -> Result<bool> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err(dataset::invalid("无效文件内容"));
    };
    if data.len() > 64 * 1024 * 1024 {
        return Err(dataset::invalid("导出文件超过 64 MiB"));
    }
    let (name, kind) = if data.starts_with(b"PK\x03\x04") {
        ("DataPilot.xlsx", "xlsx")
    } else {
        ("DataPilot.json", "json")
    };
    let bytes = data.clone();
    let Some(path) = pick_save_file(&window, "导出文件", name, kind, kind).await? else {
        return Ok(false);
    };
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(kind))
    {
        return Err(dataset::invalid("文件扩展名与导出格式不符"));
    }
    tokio::task::spawn_blocking(move || export::save_data(&path, &bytes))
        .await
        .map_err(export::file_error)??;
    Ok(true)
}

#[tauri::command]
fn take_query_copy(window: WebviewWindow, state: State<Workspace>) -> Result<serde_json::Value> {
    lock(&state.copies)
        .remove(window.label())
        .ok_or_else(|| dataset::invalid("查询副本已失效，请从主窗口重新打开"))
}

#[tauri::command]
async fn open_query_window(
    app: tauri::AppHandle,
    source: WebviewWindow,
    query: serde_json::Value,
) -> Result<()> {
    if source.label() != "main" {
        return Err(dataset::invalid("请从主窗口打开查询"));
    }
    let label = format!("query-{}", Uuid::new_v4());
    let payload = serde_json::to_string(&query).map_err(export::file_error)?;
    if payload.len() > query::MAX_SCRIPT_BYTES {
        return Err(dataset::invalid("查询副本超过 8 MiB"));
    }
    let state = app.state::<Workspace>();
    lock(&state.copies).insert(label.clone(), query);
    let created =
        tauri::WebviewWindowBuilder::new(&app, &label, tauri::WebviewUrl::App("index.html".into()))
            .title("DataPilot · 独立查询")
            .inner_size(960., 680.)
            .min_inner_size(660., 420.)
            .build();
    match created {
        Err(e) => {
            lock(&state.copies).remove(&label);
            return Err(export::file_error(e));
        }
        Ok(window) => window.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                lock(&app.state::<Workspace>().copies).remove(&label);
            }
        }),
    }
    Ok(())
}

#[tauri::command]
async fn save_diagram(window: WebviewWindow, svg: String) -> Result<bool> {
    if svg.len() > query::MAX_SCRIPT_BYTES || !svg.starts_with("<svg ") {
        return Err(dataset::invalid("关系图无效或超过 8 MiB"));
    }
    let Some(path) =
        pick_save_file(&window, "导出关系图", "DataPilot-ER.svg", "SVG 图像", "svg").await?
    else {
        return Ok(false);
    };
    tokio::task::spawn_blocking(move || export::save_script(&path, &svg))
        .await
        .map_err(export::file_error)??;
    Ok(true)
}

#[tauri::command]
async fn save_sql_file(window: WebviewWindow, sql: String) -> Result<bool> {
    let Some(path) = pick_save_file(
        &window,
        "另存为 SQL 文件",
        "DataPilot-query.sql",
        "SQL 脚本",
        "sql",
    )
    .await?
    else {
        return Ok(false);
    };
    tokio::task::spawn_blocking(move || export::save_script(&path, &sql))
        .await
        .map_err(export::file_error)??;
    Ok(true)
}

fn portable_folder() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let directory = executable.parent()?;
    directory
        .join("DataPilot.portable")
        .is_file()
        .then(|| directory.join("DataPilot.data"))
}

#[cfg(windows)]
fn show_startup_error(error: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let title: Vec<u16> = "DataPilot 启动失败\0".encode_utf16().collect();
    let message: Vec<u16> = format!(
        "{error}\n\n请检查应用数据目录的访问权限和 Microsoft Edge WebView2 Runtime 是否已安装。\0"
    )
    .encode_utf16()
    .collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        )
    };
}

fn main() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let folder = match portable_folder() {
                Some(folder) => folder,
                None => app.path().app_local_data_dir()?,
            };
            let store = Store::open(folder.clone())
                .map_err(|error| std::io::Error::other(error.message))?;
            app.manage(Workspace {
                folder,
                restore_files: Mutex::default(),
                copies: Mutex::default(),
                csv: Mutex::default(),
                store: Mutex::new(store),
                sessions: Sessions::default(),
                tasks: TaskRegistry::default(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load_workspace,
            save_profile,
            copy_profile,
            remove_profile,
            reorder_profiles,
            save_settings,
            test_connection,
            open_connection,
            cancel_request,
            close_connection,
            load_catalog,
            load_table_page,
            run_query,
            load_query_library,
            save_query_library,
            release_query_csv,
            export_full_query,
            inspect_objects,
            design_sql,
            visual_sql,
            load_table_info,
            load_structure,
            load_indexes,
            load_view_definition,
            load_query_objects,
            load_query_columns,
            delete_table_row,
            save_table_row,
            save_table_rows,
            row_sql::copy_row_sql,
            load_table_ddl,
            copy_tables,
            export_table_csv,
            export_query_csv,
            save_data_file,
            take_query_copy,
            open_query_window,
            save_diagram,
            save_sql_file,
            open_sql_file,
            pick_restore_file,
            restore_database,
            scheduled_backup,
            export_sql,
        ])
        .run(tauri::generate_context!());
    if let Err(error) = result {
        #[cfg(windows)]
        show_startup_error(&error.to_string());
        #[cfg(not(windows))]
        eprintln!("{error}");
        std::process::exit(1);
    }
}
