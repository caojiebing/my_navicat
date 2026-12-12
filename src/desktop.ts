import { Channel, invoke, isTauri } from '@tauri-apps/api/core'
import type { CatalogRequest, Draft, ExportProgress, ExportResult, ExportTarget, Field, GridOptions, IndexColumn, Profile, QueryObject, QueryResult, Relation, RowEdit, Settings, TablePage } from './model'

interface Bootstrap {
  profiles: Profile[]
  settings: Settings
  portable: boolean
  onlineIds: string[]
}

function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) {
    return Promise.reject({ kind: 'runtime', message: '请在 DataPilot 桌面程序中连接数据库。' })
  }
  return invoke<T>(command, args)
}

export const desktop = {
  available: isTauri,
  load: () => call<Bootstrap>('load_workspace'),
  save: (draft: Draft) => call<Profile>('save_profile', { draft }),
  copy: (id: string) => call<Profile>('copy_profile', { id }),
  remove: (id: string) => call<void>('remove_profile', { id }),
  reorder: (order: string[], moved: string, group: string) =>
    call<Profile[]>('reorder_profiles', { order, moved, group }),
  settings: (settings: Settings) => call<Settings>('save_settings', { settings }),
  test: (draft: Draft, requestId: string) => call<void>('test_connection', { draft, requestId }),
  open: (id: string, requestId: string, input: string | null) =>
    call<void>('open_connection', { id, requestId, input }),
  close: (id: string) => call<void>('close_connection', { id }),
  cancel: (requestId: string) => call<void>('cancel_request', { requestId }),
  catalog: (id: string, request: CatalogRequest) => call<string[]>('load_catalog', { id, request }),
  tablePage: (id: string, table: Relation, page: number, size: number, options?: GridOptions) =>
    call<TablePage>('load_table_page', { id, table, page, size, options }),
  exportSql: (id: string, requestId: string, target: ExportTarget, onProgress?: (update: ExportProgress) => void) =>
    call<ExportResult | null>('export_sql', { id, requestId, target, progress: onProgress ? new Channel(onProgress) : undefined }),
  loadStructure: (id: string, table: Relation) => call<Field[]>('load_structure', { id, table }),
  loadIndexes: (id: string, table: Relation) => call<IndexColumn[]>('load_indexes', { id, table }),
  viewDefinition: (id: string, view: Relation) => call<string>('load_view_definition', { id, view }),
  queryObjects: (id: string, database: string) => call<QueryObject[]>('load_query_objects', { id, database }),
  queryColumns: (id: string, table: Relation) => call<string[]>('load_query_columns', { id, table }),
  deleteRow: (id: string, table: Relation, keyColumns: string[], key: string[]) =>
    call<void>('delete_table_row', { id, table, keyColumns, key }),
  rowSql: (table: Relation, data: TablePage, index: number, kind: 'INSERT' | 'UPDATE' | 'SELECT') =>
    call<string>('copy_row_sql', { table, engine: data.engine, columns: data.sqlColumns, row: data.rows[index], kind }),
  saveRow: (id: string, table: Relation, edit: RowEdit) =>
    call<void>('save_table_row', { id, table, edit }),
  tableDdl: (id: string, table: Relation) => call<string>('load_table_ddl', { id, table }),
  exportTableCsv: (id: string, requestId: string, table: Relation, options: GridOptions) =>
    call<ExportResult | null>('export_table_csv', { id, requestId, table, options }),
  exportQueryCsv: (columns: string[], rows: Array<Array<string | null>>) =>
    call<boolean>('export_query_csv', { columns, rows }),
  saveSql: (sql: string) => call<boolean>('save_sql_file', { sql }),
  openSql: () => call<string | null>('open_sql_file'),
  query: (id: string, requestId: string, database: string, sql: string) =>
    call<QueryResult>('run_query', { id, requestId, database, sql }),
}
