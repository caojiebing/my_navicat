import { Channel, invoke, isTauri } from '@tauri-apps/api/core'
import type { CatalogRequest, Draft, ExportProgress, ExportResult, ExportTarget, Field, GridOptions, IndexColumn, Profile, QueryObject, QueryResult, Relation, RowEdit, Settings, TableInfo, TablePage } from './model'

export interface RestoreProgress {
  checking: boolean
  percent: number
  tables: number
  rows: number
  table: string
}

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
  tableInfo: (id: string, database: string, schema: string | null) =>
    call<TableInfo[]>('load_table_info', { id, database, schema }),
  tablePage: (id: string, table: Relation, page: number, size: number, options?: GridOptions) =>
    call<TablePage>('load_table_page', { id, table, page, size, options }),
  scheduledBackup: (id: string, database: string, requestId: string) =>
    call<ExportResult>('scheduled_backup', { id, database, requestId }),
  pickRestoreFile: () => call<[string, string] | null>('pick_restore_file'),
  restoreDatabase: (id: string, requestId: string, token: string, database: string, create: boolean,
    onProgress: (update: RestoreProgress) => void) =>
    call<RestoreProgress>('restore_database', { id, requestId, token, database, create, progress: new Channel(onProgress) }),
  exportSql: (id: string, requestId: string, target: ExportTarget, onProgress?: (update: ExportProgress) => void) =>
    call<ExportResult | null>('export_sql', { id, requestId, target, progress: onProgress ? new Channel(onProgress) : undefined }),
  inspect: (id: string, table: Relation, kind: string) =>
    call<(string | null)[][]>('inspect_objects', { id, table, kind }),
  visualSql: (id: string, design: import('./visual-query').VisualQuery) =>
    call<string>('visual_sql', { id, design }),
  designSql: (id: string, table: Relation, change: Record<string, unknown>) =>
    call<string>('design_sql', { id, table, change }),
  loadStructure: (id: string, table: Relation) => call<Field[]>('load_structure', { id, table }),
  loadIndexes: (id: string, table: Relation) => call<IndexColumn[]>('load_indexes', { id, table }),
  viewDefinition: (id: string, view: Relation) => call<string>('load_view_definition', { id, view }),
  queryObjects: (id: string, database: string) => call<QueryObject[]>('load_query_objects', { id, database }),
  queryColumns: (id: string, table: Relation) => call<string[]>('load_query_columns', { id, table }),
  deleteRow: (id: string, table: Relation, keyColumns: string[], key: string[]) =>
    call<void>('delete_table_row', { id, table, keyColumns, key }),
  rowSql: (table: Relation, data: TablePage, index: number, kind: 'INSERT' | 'UPDATE' | 'SELECT') =>
    call<string>('copy_row_sql', { table, engine: data.engine, columns: data.sqlColumns, row: data.rows[index], kind }),
  saveRows: (id: string, table: Relation, edits: RowEdit[]) =>
    call<void>('save_table_rows', { id, table, edits }),
  saveRow: (id: string, table: Relation, edit: RowEdit) =>
    call<void>('save_table_row', { id, table, edit }),
  copyTables: (id: string, targetId: string, requestId: string, request: {
    database: string; schema: string | null; targetDatabase: string; targetSchema: string | null
    tables: string[]; withData: boolean
  }) => call<number>('copy_tables', { id, targetId, requestId, request }),
  tableDdl: (id: string, table: Relation) => call<string>('load_table_ddl', { id, table }),
  exportTableCsv: (id: string, requestId: string, table: Relation, options: GridOptions) =>
    call<ExportResult | null>('export_table_csv', { id, requestId, table, options }),
  loadLibrary: () => call<string | null>('load_query_library'),
  saveLibrary: (value: string) => call<void>('save_query_library', { value }),
  fullCsv: (id: string) => call<boolean>('export_full_query', { id }),
  releaseCsv: (id: string) => call<void>('release_query_csv', { id }),
  plan: (id: string, requestId: string, database: string, sql: string) =>
    call<QueryResult>('run_query', { id, requestId, database, sql, plan: true }),
  exportQueryCsv: (columns: string[], rows: Array<Array<string | null>>) =>
    call<boolean>('export_query_csv', { columns, rows }),
  saveData: (data: Uint8Array) => invoke<boolean>('save_data_file',data),
  takeCopy: () => call<import('./model').QueryTabState>('take_query_copy'),
  queryWindow: (query: import('./model').QueryTabState, preferences:{indent:number;shortcut:string;keywordCase:string}) =>
    call<void>('open_query_window',{query:{...query,preferences}}),
  saveDiagram: (svg: string) => call<boolean>('save_diagram', { svg }),
  saveSql: (sql: string) => call<boolean>('save_sql_file', { sql }),
  openSql: () => call<string | null>('open_sql_file'),
  query: (id: string, requestId: string, database: string, sql: string, parameters?: string[]) =>
    call<QueryResult>('run_query', { id, requestId, database, sql, parameters }),
}
