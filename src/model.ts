export type Engine = 'mysql' | 'sqlServer' | 'postgres'
export type Theme = 'system' | 'light' | 'dark'
export type TlsMode = 'verify' | 'trustServerCertificate' | 'disabled'
export type ObjectKind = 'table' | 'view' | 'materializedView' | 'procedure' | 'function' | 'event' | 'sequence'

export interface Relation {
  database: string
  schema: string | null
  name: string
}

export interface QueryObject {
  schema: string | null
  name: string
  view: boolean
  priority: number
}

export interface ExportTarget {
  database: string
  table: Relation | null
}

export interface ExportResult {
  path: string
  tables: number
  rows: number
}

export type ExportProgress =
  | { phase: 'preparing' }
  | { phase: 'finishing' }
  | { phase: 'writing'; completedTables: number; totalTables: number; table: string; rows: number }

export interface TablePage {
  fieldTypes?: string[]
  engine?: Engine
  sqlColumns?: { name: string; primary: boolean; writable: boolean; binary: boolean; unsupported: boolean }[]
  columns: string[]
  rows: Array<Array<string | null>>
  hasNext: boolean
  stableOrder: boolean
  shortened: boolean
  rowKeys?: Array<string[] | null>
  keyColumns?: string[]
  editableColumns?: string[]
  insertable?: boolean
  truncated?: Record<number, number[]>
}

export interface GridFilter {
  column: string
  or?: boolean
  operator: 'contains' | 'equals' | 'notEquals' | 'isNull' | 'isNotNull'
  value: string
}

export interface GridSort {
  column: string
  descending: boolean
}

export interface GridOptions {
  filters?: GridFilter[]
  sorts?: GridSort[]
  filter?: GridFilter
  sort?: GridSort
}

export interface RowValue {
  column: string
  value: string | null
  previous?: string | null
}

export type RowEdit =
  | { mode: 'insert'; values: RowValue[] }
  | { mode: 'update'; keyColumns: string[]; key: string[]; values: RowValue[] }

export interface Field {
  name: string
  definition: string
  primary: number | null
  dataType: string
  nullable: boolean
  defaultValue: string | null
  comment: string | null
  identity: boolean
  generated: boolean
  unsupported: boolean
}

export interface IndexColumn {
  name: string
  method: string
  unique: boolean
  primary: boolean
  column: string | null
  included: boolean
}

export interface QueryTabState {
  sql: string
  profileId: string
  database: string
}

export interface QueryHistoryItem extends QueryTabState {
  timings?: number[]
  id: string
  date: number
}

export interface SavedQuery extends QueryHistoryItem {
  design?: import('./visual-query').VisualQuery
  name: string
  group: string
}

export interface QueryResult {
  errorLine?: number | null
  errorPosition?: number | null
  sets: Array<{ columns: string[]; rows: Array<Array<string | null>>; truncated: boolean; csvId?: string | null; rowCount?: number }>
  affectedRows: number | null
  elapsedMs: number
  omitted: boolean
  error: Failure | null
}

export interface ConnectionConfig {
  name: string
  engine: Engine
  host: string
  port: number
  user: string
  database: string
  charset: string
  timeoutSeconds: number
  tls: TlsMode
  caCertificate: string
  clientCertificate?: string
  clientKey?: string
  ssh?: { host: string; user: string; port: number } | null
  group: string
}

export interface Profile extends ConnectionConfig {
  id: string
  hasPassword: boolean
}

export interface Draft {
  id: string | null
  config: ConnectionConfig
  password: string | null
  savePassword: boolean
}

export interface Settings {
  theme: Theme
  sidebarWidth: number
  favoriteTables?: FavoriteTable[]
}

export interface FavoriteTable extends Relation {
  profileId: string
}

export const engines = {
  mysql: { name: 'MySQL', port: 3306, user: 'root', charset: 'utf8mb4', logo: '/database-logos/mysql.svg' },
  sqlServer: { name: 'SQL Server', port: 1433, user: 'sa', charset: 'Unicode', logo: '/database-logos/sql-server.svg' },
  postgres: { name: 'PostgreSQL', port: 5432, user: 'postgres', charset: 'UTF8', logo: '/database-logos/postgresql.png' },
} as const

export const engineList = Object.keys(engines) as Engine[]

export const kinds: Record<ObjectKind, string> = {
  table: '表', view: '视图', materializedView: '物化视图', procedure: '存储过程',
  function: '函数', event: '事件', sequence: '序列',
}

export const objectIcons: Record<ObjectKind, string> = {
  table: 'Table2', view: 'Eye', materializedView: 'Layers', procedure: 'FileCode2',
  function: 'Braces', event: 'Clock3', sequence: 'Columns3',
}

export const engineKinds: Record<Engine, ObjectKind[]> = {
  mysql: ['table', 'view', 'function', 'procedure', 'event'],
  sqlServer: ['table', 'view', 'procedure', 'function'],
  postgres: ['table', 'view', 'materializedView', 'function', 'sequence'],
}

export type CatalogRequest =
  | { level: 'databases' }
  | { level: 'schemas'; database: string }
  | { level: 'objects'; database: string; schema: string | null; kind: ObjectKind }

export interface TableInfo {
  name: string
  rows: string | null
  bytes: string | null
  comment: string | null
  created: string | null
}

export interface CatalogNode {
  info?: TableInfo
  id: string
  level: 'group' | 'connection' | 'database' | 'schema' | 'category' | 'object' | 'query'
  label: string
  profileId?: string
  group?: string
  database?: string
  schema?: string
  kind?: ObjectKind
  parentId?: string
}

export interface TreeRow {
  node: CatalogNode
  depth: number
  open: boolean
}

export interface WorkspaceTab {
  group?:string
  batchMode?: boolean
  pendingEdits?: boolean
  savingEdits?: boolean
  pinned?: boolean
  node: CatalogNode
  title: string
  query?: QueryTabState
  structure?: boolean
  gridOptions?: GridOptions
}

export interface Failure {
  kind: string
  message: string
}

const errorLabels: Record<string, string> = {
  validation: '请检查输入', network: '网络错误', authentication: '认证失败',
  permission: '权限不足', tls: 'TLS 连接失败', timeout: '操作超时',
  untrustedCertificate: '服务器证书不受信任',
  disconnected: '连接已断开', cancelled: '操作已取消', storage: '保存失败',
  credential: '凭据不可用', database: '数据库错误', runtime: '桌面运行时不可用',
}

export function failure(error: unknown): Failure {
  if (typeof error === 'object' && error !== null && 'kind' in error && 'message' in error) {
    return { kind: String(error.kind), message: String(error.message) }
  }
  return { kind: 'runtime', message: error instanceof Error ? error.message : String(error) }
}

export function errorLabel(error: Failure) {
  return errorLabels[error.kind] || '操作失败'
}

export function newDraft(engine: Engine, profile?: Profile): Draft {
  if (profile) {
    const { id, hasPassword, ...config } = profile
    return { id, config: { ...config, ssh: config.ssh ? { ...config.ssh } : config.ssh }, password: null, savePassword: true }
  }
  const defaults = engines[engine]
  return {
    id: null,
    config: {
      name: '', engine, host: 'localhost', port: defaults.port, user: defaults.user,
      database: '', charset: defaults.charset, timeoutSeconds: 10,
      tls: engine === 'mysql' ? 'disabled' : 'verify', caCertificate: '', group: '',
    },
    password: null,
    savePassword: true,
  }
}

export function nodeId(...parts: string[]) {
  return JSON.stringify(parts)
}
