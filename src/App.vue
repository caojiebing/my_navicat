<script setup lang="ts">
import { computed, defineAsyncComponent, onBeforeUnmount, onMounted, ref, watch, watchEffect } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { version } from '../package.json'
import { desktop } from './desktop'
import {
  engineKinds, engineList, engines, errorLabel, failure, kinds, nodeId,
  type CatalogNode, type Engine, type ExportProgress, type ExportTarget, type Failure, type FavoriteTable, type Profile, type Theme,
} from './model'
import { useWorkspace } from './workspace'
import { quoteIdentifier } from './table-design'
import ActionMenu, { type MenuItem } from './components/ActionMenu.vue'
import AppDialog from './components/AppDialog.vue'
import AppIcon from './components/AppIcon.vue'
import ConnectionDialog from './components/ConnectionDialog.vue'
import CreateTableDialog from './components/CreateTableDialog.vue'
import ExplorerTree from './components/ExplorerTree.vue'
import WorkspaceContent from './components/WorkspaceContent.vue'
import ExportDatabaseDialog from './components/ExportDatabaseDialog.vue'
import { runningBackup, tick } from './backup'

const RestoreDatabaseDialog = defineAsyncComponent(() => import('./components/RestoreDatabaseDialog.vue'))
const restoreTarget = ref<{ profile: Profile; database?: string }>()
const restoring = ref(false)
async function refreshRestore(profile: Profile, database: string) {
  if (store.states[profile.id] !== 'online') return
  await store.refresh(store.connection(profile))
  await revealTables(profile.id, database, null)
}
const writingImport = ref(false)
const BackupTools = defineAsyncComponent(() => import('./components/BackupTools.vue'))
const backupTools = ref(false)
let backupTimer: ReturnType<typeof setInterval>
const databaseTools = ['ER 关系图','数据库结构比对','会话与锁等待']
const DatabaseTools = defineAsyncComponent(() => import('./components/DatabaseTools.vue'))
const QueryDesigner = defineAsyncComponent(() => import('./components/QueryDesigner.vue'))
const ObjectTools = defineAsyncComponent(() => import('./components/ObjectTools.vue'))
const objectTool = ref('')
const DataTransfer = defineAsyncComponent(() => import('./components/DataTransfer.vue'))
const transfer = ref('')
const QueryWorkspace = defineAsyncComponent(() => import('./components/QueryWorkspace.vue'))

const store = useWorkspace()
const explorer = ref<InstanceType<typeof ExplorerTree>>()
const workspaceRoot = ref<HTMLElement>()
const themeQuery = window.matchMedia('(prefers-color-scheme: dark)')
const systemDark = ref(themeQuery.matches)
const showExplorer = ref(true)
const focusMode = ref(false)
const explorerVisible = computed(() => showExplorer.value && !focusMode.value)
const resizeWidth = ref<number>()
const menu = ref<{ id: string; items: MenuItem[]; x: number; y: number }>()
const connectionForm = ref<{ engine: Engine; profile?: Profile }>()
const tableCopy = ref<{ tables: CatalogNode[]; target: CatalogNode }>()
const copying = ref('')
const copyError = ref('')
const withData = ref(false)

function prepareCopy(tables: CatalogNode[], target: CatalogNode) {
  copyError.value = ''
  withData.value = false
  tableCopy.value = { tables, target: { ...target, schema: target.schema ?? tables[0].schema } }
}

function copyPath(node: CatalogNode) {
  return [store.profileIndex.get(node.profileId!)?.name, node.database, node.schema].filter(Boolean).join(' / ')
}

async function copyTables() {
  if (!tableCopy.value || copying.value || copyError.value) return
  const { tables, target } = tableCopy.value
  const source = tables[0]
  copying.value = crypto.randomUUID()
  notice.value = ''
  exportPath.value = ''
  try {
    const rows = await desktop.copyTables(source.profileId!, target.profileId!, copying.value, {
      database: source.database!, schema: source.schema ?? null, targetDatabase: target.database!,
      targetSchema: target.schema ?? null, tables: tables.map(item => item.label), withData: withData.value,
    })
    notice.value = `已复制 ${tables.length} 张表${withData.value ? '，' + rows.toLocaleString() + ' 行' : ''}`
    tableCopy.value = undefined
  } catch (cause) {
    const error = failure(cause)
    copyError.value = error.kind === 'cancelled' ? '已取消复制' : error.message
  } finally {
    copying.value = ''
    await revealTables(target.profileId!, target.database!, target.schema ?? null)
  }
}

const tableForm = ref<{ node: CatalogNode; engine: Engine; profileId: string; database: string }>()
const prompt = ref<{ type: 'password' | 'remove' | 'about'; profile?: Profile }>()
const password = ref('')
const alert = ref<Failure>()
const notice = ref('')
const exportPath = ref('')
const exporting = ref('')
const exportProgress = ref<ExportProgress>()
const exportError = ref<Failure>()
const cancellingExport = ref(false)
const exportDialog = ref<'backup' | 'export'>()
const importing = ref(false)
const showFavorites = ref(false)
const savingFavorites = ref(false)
const favoriteError = ref<Failure>()
const dataRefresh = ref(0)
const queryFind = ref(0)
const prefs = store.preferences
const ProfileFiles = defineAsyncComponent(()=>import('./components/ProfileFiles.vue'))
const profileFiles = ref(false)
const editPrefs = ref(false)
const grouping = ref('')
const groupName = ref('')
const tabGroups = computed(()=>[...new Set(store.tabs.map(t=>t.group).filter(Boolean))])
function applyGroup() {
  const tab = store.tabs.find(t=>t.node.id===grouping.value)
  if (tab) tab.group = groupName.value.trim()
  store.tabs.sort((a,b)=>Number(!!b.pinned)-Number(!!a.pinned) || (a.group||'').localeCompare(b.group||''))
  grouping.value = ''
}
function ratio(n:number) {
  prefs.ratio = Math.min(75,Math.max(25,Math.round(n)))
}
function resizePanes(e:PointerEvent) {
  const bar = e.currentTarget as HTMLElement
  const rect = bar.parentElement!.getBoundingClientRect()
  bar.setPointerCapture(e.pointerId)
  bar.onpointermove = p=>ratio(100*(prefs.vertical ? (p.clientY-rect.y)/rect.height : (p.clientX-rect.x)/rect.width))
  bar.onlostpointercapture = ()=>{ bar.onpointermove=null }
}
const movingTab = ref('')
const current = computed(() => store.currentNode)
const currentProfile = computed(() => store.profileIndex.get(current.value?.profileId || ''))
const contextNode = computed(() => current.value?.database ? current.value : store.activeTab?.node)
const canRefresh = computed(() => {
  const node = store.activeTab?.node.kind === 'table' ? store.activeTab.node : current.value || store.activeTab?.node
  return node?.profileId && store.states[node.profileId] === 'online'
})
const groupNames = computed(() => [...new Set(store.profiles.map(profile => profile.group).filter(Boolean))])
const activeTheme = computed(() => store.settings.theme === 'system' ? (systemDark.value ? 'dark' : 'light') : store.settings.theme)
const sidebarWidth = computed(() => resizeWidth.value ?? store.settings.sidebarWidth)
const connecting = computed(() => store.profiles.filter(profile => store.states[profile.id] === 'connecting').length)
const stateNames = { offline: '未连接', online: '已连接', connecting: '正在连接', failed: '连接失败' }
const divider: MenuItem = { label: '', divider: true, action: () => {} }
const onlineProfiles = computed(() => store.profiles.filter(item => store.states[item.id] === 'online'))
const activeQuery = computed(() => store.activeTab?.query)

function newQuery(node?: CatalogNode, sql = '') {
  const context = node || (current.value?.profileId ? current.value : store.activeTab?.node)
  const id = node?.profileId || activeQuery.value?.profileId || context?.profileId || onlineProfiles.value[0]?.id || store.profiles[0]?.id || ''
  const database = node?.database || activeQuery.value?.database || context?.database || ''
  store.openQuery({ profileId: id, database, sql })
}

function selectFrom(node: CatalogNode, count = false) {
  const profile = store.profileIndex.get(node.profileId || '')
  if (!profile || !node.database || store.states[profile.id] !== 'online') return
  const engine = profile.engine
  const path = [node.schema ?? node.database, node.label].map(part => quoteIdentifier(engine, part)).join('.')
  const rows = engine === 'sqlServer' ? `SELECT TOP (1000) * FROM ${path};` : `SELECT * FROM ${path} LIMIT 1000;`
  const countFunction = engine === 'sqlServer' ? 'COUNT_BIG' : 'COUNT'
  newQuery(node, count ? `SELECT ${countFunction}(*) AS row_count FROM ${path};` : rows)
}

const favorites = computed(() => (store.settings.favoriteTables ?? []).filter(item => store.profileIndex.has(item.profileId)))
function favoriteId(table: FavoriteTable) {
  return nodeId(table.profileId, table.database, table.schema ?? '', table.name)
}
function tableFavorite(node: CatalogNode): FavoriteTable | undefined {
  if (!node.profileId || !node.database || node.level !== 'object' || node.kind !== 'table') return
  return { profileId: node.profileId, database: node.database, schema: node.schema ?? null, name: node.label }
}
async function toggleFavorite(table: FavoriteTable) {
  if (savingFavorites.value) return
  const before = [...favorites.value]
  const next = before.filter(item => favoriteId(item) !== favoriteId(table))
  if (next.length === before.length) {
    if (next.length >= 200) {
      favoriteError.value = { kind: 'validation', message: '最多收藏 200 张表' }
      if (!showFavorites.value) report(favoriteError.value)
      return
    }
    next.unshift(table)
  }
  savingFavorites.value = true
  favoriteError.value = undefined
  try {
    await store.applySettings({ ...store.settings, favoriteTables: next })
  } catch (cause) {
    store.settings.favoriteTables = before
    favoriteError.value = failure(cause)
    if (!showFavorites.value) report(favoriteError.value)
  } finally {
    savingFavorites.value = false
  }
}
function openFavorite(item: FavoriteTable) {
  const profile = store.profileIndex.get(item.profileId)
  if (!profile) return
  const databaseId = nodeId(store.connection(profile).id, item.database)
  const scopeId = item.schema ? nodeId(databaseId, item.schema) : databaseId
  const parentId = nodeId(scopeId, 'table')
  showFavorites.value = false
  activate({
    id: nodeId(parentId, item.name), label: item.name, level: 'object', kind: 'table',
    profileId: item.profileId, database: item.database, schema: item.schema ?? undefined, parentId,
  })
}

async function importSql() {
  if (importing.value) return
  importing.value = true
  try {
    const sql = await desktop.openSql()
    if (sql !== null) newQuery(undefined, sql)
  } finally {
    importing.value = false
  }
}

function systemChanged(event: MediaQueryListEvent) { systemDark.value = event.matches }
watch(() => store.active, () => {
  workspaceRoot.value?.querySelector<HTMLElement>('.tabbar [aria-selected="true"]')?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' })
}, { flush: 'post' })
watchEffect(() => { document.documentElement.dataset.theme = activeTheme.value })

function report(error: unknown) {
  alert.value = failure(error)
  notice.value = ''
}

function run(action: () => Promise<unknown>) {
  void action().catch(report)
}

function create(engine: Engine, profile?: Profile) {
  alert.value = undefined
  connectionForm.value = { engine, profile }
}

function listConnections(): MenuItem[] {
  return engineList.map(engine => ({ label: engines[engine].name, engine, action: () => create(engine) }))
}

function atButton(event: MouseEvent, id: string, items: MenuItem[]) {
  if (menu.value?.id === id) {
    menu.value = undefined
    return
  }
  const bounds = (event.currentTarget as HTMLElement).getBoundingClientRect()
  menu.value = { id, items, x: bounds.left, y: bounds.bottom + 2 }
}

async function connect(profile: Profile, input: string | null) {
  alert.value = undefined
  notice.value = ''
  await store.open(profile, input)
  const cause = store.connectionErrors[profile.id]
  if (cause) report(cause)
}

function start(profile: Profile) {
  if (store.states[profile.id] === 'online' || store.states[profile.id] === 'connecting') return
  if (profile.hasPassword && store.connectionErrors[profile.id]?.kind !== 'credential') {
    run(() => connect(profile, null))
  } else {
    password.value = ''
    prompt.value = { type: 'password', profile }
  }
}

function submitPassword() {
  if (!prompt.value?.profile) return
  const profile = prompt.value.profile
  const secret = password.value
  closePrompt()
  run(() => connect(profile, secret))
}

function closePrompt() {
  prompt.value = undefined
  password.value = ''
}

async function remove() {
  const profile = prompt.value?.profile
  if (!profile) return
  closePrompt()
  await store.removeProfile(profile.id)
  notice.value = '连接已移除'
}

function activate(node: CatalogNode) {
  if (node.level === 'group') {
    void store.setExpanded(node, !store.isExpanded(node))
    return
  }
  if (node.level === 'connection') {
    const profile = store.profileIndex.get(node.profileId || '')
    if (!profile) return
    if (store.states[profile.id] === 'online') void store.setExpanded(node, !store.isExpanded(node))
    else start(profile)
    return
  }
  store.openTab(node)
  if (node.level !== 'object') void store.setExpanded(node, true)
}

function refresh(node?: CatalogNode) {
  const active = store.activeTab?.node
  const activeRelation = active?.level === 'object' && (active.kind === 'table' || active.kind === 'view' || active.kind === 'materializedView')
    ? active : undefined
  if (activeRelation && (!node || node.id === activeRelation.id)) {
    dataRefresh.value++
    return
  }
  node ??= current.value || active
  if (!node) return
  const target = node.level === 'object' && node.parentId ? store.findNode(node.parentId) || {
    ...node, id: node.parentId, level: 'category' as const, label: kinds[node.kind || 'table'],
  } : node
  void store.refresh(target)
}

function search() {
  if (activeQuery.value) {
    queryFind.value++
    return
  }
  const field = workspaceRoot.value?.querySelector<HTMLInputElement>('.field-search input')
  if (field) field.focus()
  else {
    focusMode.value = false
    showExplorer.value = true
    requestAnimationFrame(() => explorer.value?.focusSearch())
  }
}

async function openCategory(kind: 'table' | 'view' | 'function', event: MouseEvent) {
  const node = contextNode.value
  if (!node?.database || !node.profileId || !canOpenCategory(kind)) return
  const profile = store.profileIndex.get(node.profileId)
  const databaseId = nodeId(nodeId('connection', node.profileId), node.database)
  function show(scope: CatalogNode, schema?: string) {
    const container: CatalogNode = {
      ...scope, schema, id: schema ? nodeId(databaseId, schema) : databaseId,
      level: schema ? 'schema' : 'database',
    }
    const category = store.categories(container).find(item => item.kind === kind)
    if (category) store.openTab(category)
  }
  if (profile?.engine === 'mysql' || node.schema) {
    show(node, node.schema)
    return
  }
  const id = `schema-${kind}`
  const placeholder: MenuItem = { label: '正在读取架构…', disabled: true, action: () => {} }
  atButton(event, id, [placeholder])
  const opened = menu.value
  if (opened?.id !== id) return
  try {
    const cached = store.children({ ...node, id: databaseId, level: 'database' })
    const schemas = cached.length ? cached.map(item => item.label)
      : await desktop.catalog(node.profileId, { level: 'schemas', database: node.database })
    if (menu.value !== opened) return
    opened.items = schemas.length ? schemas.map(schema => ({
      label: schema, icon: 'Layers', action: () => show(node, schema),
    })) : [{ ...placeholder, label: '没有可用架构' }]
  } catch (cause) {
    if (menu.value !== opened) return
    menu.value = undefined
    report(cause)
  }
}

function canOpenCategory(kind: 'table' | 'view' | 'function') {
  const node = contextNode.value
  const profile = store.profileIndex.get(node?.profileId || '')
  return !!(node?.database && profile && store.states[profile.id] === 'online' &&
    engineKinds[profile.engine].includes(kind))
}

function copy(label: string) {
  run(async () => {
    await navigator.clipboard.writeText(label)
    alert.value = undefined
    notice.value = '已复制'
  })
}

function exportScope(node?: CatalogNode): { id: string; target: ExportTarget } | undefined {
  if (!node?.profileId || !node.database || store.states[node.profileId] !== 'online') return
  if (node.level === 'database') {
    return { id: node.profileId, target: { database: node.database, table: null } }
  }
  if (node.level === 'object' && node.kind === 'table') {
    return { id: node.profileId, target: { database: node.database,
      table: { database: node.database, schema: node.schema ?? null, name: node.label } } }
  }
}

const toolbarExport = computed(() => {
  const query = activeQuery.value
  if (query?.database && store.states[query.profileId] === 'online') {
    return { id: query.profileId, target: { database: query.database, table: null } }
  }
  return exportScope(current.value) || exportScope(store.activeTab?.node)
})

function chooseExport(mode: 'backup' | 'export') {
  if (mode === 'export' && toolbarExport.value) void exportSql(toolbarExport.value)
  else exportDialog.value = mode
}

async function exportSql(scope?: ReturnType<typeof exportScope>) {
  if (!scope || exporting.value) return
  const requestId = crypto.randomUUID()
  exporting.value = requestId
  exportProgress.value = undefined
  exportError.value = undefined
  cancellingExport.value = false
  exportPath.value = ''
  alert.value = undefined
  notice.value = ''
  try {
    const result = await desktop.exportSql(scope.id, requestId, scope.target, update => {
      if (exporting.value === requestId) exportProgress.value = update
    })
    if (result) {
      exportProgress.value ??= { phase: 'finishing' }
      exportPath.value = result.path
      notice.value = `已导出 ${result.tables} 张表，${result.rows} 行`
    }
  } catch (error) {
    const cause = failure(error)
    if (cause.kind === 'cancelled') notice.value = '导出已取消'
    else if (exportProgress.value) exportError.value = cause
    else report(error)
  } finally {
    exporting.value = ''
  }
}

async function cancelExport() {
  const requestId = exporting.value
  if (!requestId || cancellingExport.value) return
  cancellingExport.value = true
  exportError.value = undefined
  try {
    await desktop.cancel(requestId)
  } catch (error) {
    if (exporting.value !== requestId) return
    cancellingExport.value = false
    exportError.value = failure(error)
  }
}

function closeExportProgress() {
  if (!exporting.value) exportProgress.value = undefined
}

async function tableCreated(name: string, schema: string | null) {
  const form = tableForm.value
  tableForm.value = undefined
  exportPath.value = ''
  notice.value = `已创建表 ${name}`
  if (!form) return
  await revealTables(form.profileId, form.database, schema)
}

async function revealTables(profileId: string, name: string, schema: string | null) {
  const profile = store.profileIndex.get(profileId)
  if (!profile) return
  const database = store.children(store.connection(profile)).find(node => node.database === name)
  if (!database) return
  await store.setExpanded(database, true)
  const container = schema ? store.children(database).find(item => item.level === 'schema' && item.schema === schema) : database
  if (!container) return
  if (schema) await store.setExpanded(container, true)
  const tables = store.children(container).find(item => item.kind === 'table')
  if (!tables) return
  await store.load(tables, true)
  await store.setExpanded(tables, true)
}

function createTableTarget(node: CatalogNode) {
  const profile = store.profileIndex.get(node.profileId || '')
  if (!profile || !node.database || store.states[profile.id] !== 'online') return
  tableForm.value = { node, engine: profile.engine, profileId: profile.id, database: node.database }
}

function nodeContext(node: CatalogNode, x: number, y: number) {
  if (node.level === 'group') {
    menu.value = { id: node.id, x, y, items: listConnections() }
    return
  }
  const profile = store.profileIndex.get(node.profileId || '')
  if (node.level === 'connection' && profile) {
    const state = store.states[profile.id]
    const disconnectIds = store.profiles.filter(item =>
      store.selected.includes(store.connection(item).id) && store.states[item.id] === 'online').map(item => item.id)
    const closeIds = disconnectIds.includes(profile.id) ? disconnectIds : [profile.id]
    menu.value = { id: node.id, x, y, items: [
      { label: '打开连接', icon: 'Plug', disabled: state === 'online' || state === 'connecting', action: () => start(profile) },
      { label: state === 'connecting' ? '取消连接' : closeIds.length > 1 ? '关闭所选连接' : '关闭连接', icon: 'Unplug',
        disabled: state !== 'online' && state !== 'connecting', action: () => run(() => Promise.all(closeIds.map(id => store.disconnect(id)))) },
      divider,
      { label: '编辑连接 / 重命名', icon: 'Pencil', disabled: state === 'connecting', action: () => create(profile.engine, profile) },
      { label: '复制连接', icon: 'Copy', action: () => run(() => store.copyProfile(profile.id)) },
      { label: '移除连接', icon: 'Trash2', disabled: state === 'connecting', danger: true, action: () => { prompt.value = { type: 'remove', profile } } },
      divider,
      ...(profile.engine === 'mysql' ? [{ label: '导入数据库', icon: 'Upload', disabled: state !== 'online',
        action: () => { restoreTarget.value = { profile } } }] : []),
      { label: '刷新数据库', icon: 'RefreshCw', shortcut: 'F5', disabled: state !== 'online', action: () => refresh(node) },
    ] }
    return
  }
  const scope = exportScope(node)
  const table = node.level === 'object' && node.kind === 'table'
  const view = node.level === 'object' && (node.kind === 'view' || node.kind === 'materializedView')
  const online = !!profile && store.states[profile.id] === 'online'
  const favorite = tableFavorite(node)
  const canCreateTable = !!profile && !!node.database && (node.level === 'database' || node.level === 'schema'
    || node.level === 'category' && node.kind === 'table')
  const exportMenu: MenuItem[] = node.level === 'database' || table ? [
    { label: table ? '导出表结构和数据' : '导出数据库', icon: 'Download',
      disabled: !scope || !!exporting.value, action: () => void exportSql(scope) },
  ] : []
  menu.value = { id: node.id, x, y, items: [
    { label: table ? '查看数据' : view ? '查看视图定义' : node.level === 'object' ? '查看对象' : '打开',
      icon: view ? 'Eye' : 'FolderOpen', action: () => activate(node) },
    ...(canCreateTable ? [{
      label: '新建表', icon: 'Plus', disabled: !online, action: () => createTableTarget(node),
    }] : []),
    ...(table ? [{ label: '查看表结构', icon: 'Columns3', action: () => store.openStructure(node) }] : []),
    ...(table || view ? [
      { label: '在查询页生成 SELECT', icon: 'Terminal', disabled: !online, action: () => selectFrom(node) },
      { label: '在查询页统计行数', icon: 'Code2', disabled: !online, action: () => selectFrom(node, true) },
    ] : []),
    ...(favorite ? [{
      label: favorites.value.some(item => favoriteId(item) === favoriteId(favorite)) ? '取消收藏' : '收藏表',
      icon: 'Star', disabled: savingFavorites.value, action: () => void toggleFavorite(favorite),
    }] : []),
    ...(node.level === 'database' ? [{ label: '新建查询', icon: 'Terminal', action: () => newQuery(node) }] : []),
    ...(node.level === 'database' && profile?.engine === 'mysql' ? [{
      label: '导入数据库', icon: 'Upload', disabled: !online,
      action: () => { restoreTarget.value = { profile, database: node.database } },
    }] : []),
    ...exportMenu,
    { label: '复制名称', icon: 'Copy', action: () => copy(node.label) },
    { label: '刷新', icon: 'RefreshCw', shortcut: 'F5', disabled: !profile || store.states[profile.id] !== 'online', action: () => refresh(node) },
  ] }
}

const otherQuery = ref('')
watch(() => [store.active, store.split, store.tabs.length], () => {
  const other = store.tabs.filter(t => t.query && t.node.id !== store.split)
  if (other.some(t => t.node.id === store.active)) otherQuery.value = store.active
  else if (!other.some(t => t.node.id === otherQuery.value)) otherQuery.value = other[0]?.node.id || ''
}, { immediate: true })
const dual = computed(() => !!(activeQuery.value && store.split && otherQuery.value))
function closeActive() {
  store.closeTabs(tab => tab.node.id === store.active)
}

function tabContext(id: string, event: MouseEvent) {
  const index = store.tabs.findIndex(tab => tab.node.id === id)
  menu.value = { id, x: event.clientX, y: event.clientY, items: [
    ...(store.tabs[index]?.query ? [
      { label:'在独立窗口打开副本',icon:'Monitor',action:()=>run(()=>desktop.queryWindow(store.tabs[index].query!,{indent:prefs.indent,shortcut:prefs.shortcut,keywordCase:prefs.keywordCase})) },
      { label:'标签分组',icon:'Folder',action:()=>{ grouping.value=id; groupName.value=store.tabs[index].group || '' } },
      ...[false,true].map(vertical=>({
        label:store.split===id && prefs.vertical===vertical ? '取消分屏' : vertical ? '在下方分屏':'在右侧分屏',icon:'PanelRight',
        disabled:store.tabs.filter(t=>t.query).length<2,
        action:()=>{
          store.split = store.split===id && prefs.vertical===vertical ? '' : id
          prefs.vertical = vertical
          if (!activeQuery.value) store.active=id
        }
      }))
    ] : []),
    { label: store.tabs[index]?.pinned ? '取消固定' : '固定标签页', icon: 'Pin', action: () => store.togglePin(id) },
    { label: '关闭标签页', icon: 'X', shortcut: 'Ctrl W', action: () => store.closeTabs(tab => tab.node.id === id) },
    { label: '关闭其他标签页', disabled: !store.tabs.some(tab => !tab.pinned && tab.node.id !== id), action: () => store.closeTabs(tab => !tab.pinned && tab.node.id !== id) },
    { label: '关闭左侧标签页', disabled: !store.tabs.slice(0, index).some(tab => !tab.pinned),
      action: () => store.closeUnpinned(0, index) },
    { label: '关闭右侧标签页', disabled: index === store.tabs.length - 1, action: () => store.closeUnpinned(index + 1) },
    { label: '关闭未固定标签页', disabled: !store.tabs.some(tab => !tab.pinned), action: () => store.closeUnpinned() },
    divider,
    { label: '恢复最近关闭的标签页', disabled: !store.closed.length, action: store.reopen },
  ] }
}

function changeTheme(theme: Theme) {
  run(() => store.applySettings({ ...store.settings, theme }))
}

function menuItems(label: string): MenuItem[] {
  switch (label) {
    case '文件': return [...listConnections(), divider,
      {label:'连接配置导入导出',icon:'Settings2',action:()=>{profileFiles.value=true}},
      { label: '打开 SQL 文件…', icon: 'Upload', disabled: importing.value, action: () => run(importSql) },
      { label: '关闭当前标签页', shortcut: 'Ctrl W', disabled: !store.active, action: closeActive }]
    case '编辑': return [
      {label:'SQL 编辑器设置',icon:'Settings2',action:()=>{editPrefs.value=true}},
      { label: '查找', icon: 'Search', shortcut: 'Ctrl F', action: search },
      { label: '复制对象名称', icon: 'Copy', disabled: !current.value, action: () => { if (current.value) copy(current.value.label) } },
    ]
    case '查看': return [
      { label: focusMode.value ? '退出专注模式' : '专注模式', shortcut: 'F11', action: () => { focusMode.value = !focusMode.value } },
      { label: explorerVisible.value ? '隐藏资源管理器' : '显示资源管理器', icon: 'ListTree',
        action: () => { showExplorer.value = !explorerVisible.value; focusMode.value = false } },
      { label: '表收藏', icon: 'Star', action: () => { showFavorites.value = true } },
      divider,
      { label: '浅色', icon: 'Sun', action: () => changeTheme('light') },
      { label: '深色', icon: 'Moon', action: () => changeTheme('dark') },
      { label: '跟随系统', icon: 'Monitor', action: () => changeTheme('system') },
    ]
    case '工具': return [
      { label: '备份与恢复', icon: 'HardDrive', action: () => { backupTools.value = true } },
      ...['跨库对象搜索', '图形化查询', ...databaseTools, '过程与函数', '用户与角色'].map(label => ({ label, disabled: !onlineProfiles.value.length, action: () => { objectTool.value = label } })),
      divider,
      ...['导入 CSV / Excel / JSON', '表结构与数据比对', '跨库传输'].map(label => ({ label, disabled: !onlineProfiles.value.length, action: () => { transfer.value = label } })),
      divider,
      { label: '刷新当前对象', icon: 'RefreshCw', shortcut: 'F5', disabled: !canRefresh.value, action: () => refresh() },
      { label: '新建查询', icon: 'Terminal', shortcut: 'Ctrl N', action: () => newQuery() },
    ]
    case '窗口': return [
      { label: '工作区', icon: 'Monitor', action: () => { store.active = '' } },
      ...store.tabs.map(tab => ({ label: tab.title, icon: 'Folder', action: () => { store.active = tab.node.id } })),
      divider,
      { label: '恢复最近关闭的标签页', disabled: !store.closed.length, action: store.reopen },
      { label: '关闭未固定标签页', disabled: !store.tabs.some(tab => !tab.pinned), action: () => store.closeUnpinned() },
    ]
    default: return [{ label: '关于 DataPilot', icon: 'CircleHelp', action: () => { prompt.value = { type: 'about' } } }]
  }
}

const tools = [
  { title: '表', icon: 'Table2', category: 'table' },
  { title: '视图', icon: 'Eye', category: 'view' },
  { title: '函数', icon: 'Braces', category: 'function' },
  { title: '查询', icon: 'Terminal', separator: true },
  { title: '备份', icon: 'HardDrive' },
  { title: '导入', icon: 'Upload', separator: true },
  { title: '导出', icon: 'Download' },
] as const
type ToolbarTool = (typeof tools)[number]
function toolEnabled(tool: ToolbarTool) {
  if (tool.title === '查询') return true
  if (tool.title === '导入') return !importing.value
  if (tool.title === '导出' || tool.title === '备份') return !exporting.value
  return 'category' in tool && canOpenCategory(tool.category)
}
function toolClick(tool: ToolbarTool, event: MouseEvent) {
  if (tool.title === '查询') newQuery()
  else if (tool.title === '导入') run(importSql)
  else if (tool.title === '导出' || tool.title === '备份') chooseExport(tool.title === '备份' ? 'backup' : 'export')
  else if ('category' in tool) void openCategory(tool.category, event)
}

function applyWidth(width: number) {
  run(() => store.applySettings({ ...store.settings, sidebarWidth: Math.min(460, Math.max(196, Math.round(width))) }))
}

function resize(event: PointerEvent) {
  if (event.button !== 0) return
  event.preventDefault()
  const separator = event.currentTarget as HTMLElement
  separator.setPointerCapture(event.pointerId)
  const left = workspaceRoot.value?.getBoundingClientRect().left || 0
  const move = (moveEvent: PointerEvent) => {
    resizeWidth.value = Math.min(460, Math.max(196, Math.round(moveEvent.clientX - left)))
  }
  const finish = () => {
    if (resizeWidth.value !== undefined) applyWidth(resizeWidth.value)
    resizeWidth.value = undefined
    separator.removeEventListener('pointermove', move)
    separator.removeEventListener('lostpointercapture', finish)
  }
  separator.addEventListener('pointermove', move)
  separator.addEventListener('lostpointercapture', finish)
}

function globalKey(event: KeyboardEvent) {
  const ctrl = event.ctrlKey || event.metaKey
  const key = event.key.toLowerCase()
  if (connectionForm.value || prompt.value || exportDialog.value || document.querySelector('dialog[open]')) {
    if (ctrl && key === 's' && connectionForm.value) {
      event.preventDefault()
      document.querySelector<HTMLFormElement>('dialog[open] form')?.requestSubmit()
    }
    return
  }
  if (menu.value || event.defaultPrevented) return
  if (key === 'f11') {
    event.preventDefault()
    if (!event.repeat) focusMode.value = !focusMode.value
  } else if (ctrl && key === 'n') {
    event.preventDefault()
    newQuery()
  } else if (ctrl && event.shiftKey && key === 'f') {
    event.preventDefault()
    focusMode.value = false
    showExplorer.value = true
    requestAnimationFrame(() => explorer.value?.focusSearch())
  } else if (ctrl && key === 'f' && !activeQuery.value) {
    event.preventDefault()
    search()
  } else if (ctrl && key === 'w') {
    event.preventDefault()
    closeActive()
  } else if (ctrl && key === 'tab') {
    event.preventDefault()
    const ids = ['', ...store.tabs.map(tab => tab.node.id)]
    const index = ids.indexOf(store.active)
    store.active = ids[(index + (event.shiftKey ? -1 : 1) + ids.length) % ids.length]
  } else if (key === 'f5') {
    event.preventDefault()
    refresh()
  } else if (ctrl && event.shiftKey && key === 't') {
    event.preventDefault()
    store.reopen()
  }
}

const exiting = ref(false)
const affectedTabs = computed(() => store.tabs.filter(tab =>
  (exiting.value || store.closing.includes(tab.node.id)) && (tab.pendingEdits || tab.savingEdits)))
const writing = computed(() => affectedTabs.value.some(tab => tab.savingEdits))
function cancelClosing() {
  exiting.value = false
  store.closing = []
}
function discardAndClose() {
  if (writing.value) return
  if (exiting.value) run(async () => {
    await store.flushLibrary()
    await getCurrentWindow().destroy()
  })
  else store.confirmClose()
}
let unlisten: (() => void) | undefined
onMounted(() => {
  void store.initialize()
  backupTimer = setInterval(() => void tick(onlineProfiles.value.map(p => p.id)), 15000)
  if (desktop.available()) {
    try {
      void getCurrentWindow().onCloseRequested(async event => {
        if (restoring.value || copying.value || writingImport.value || runningBackup.value) {
          event.preventDefault()
          alert.value = { kind: 'validation', message: '请等待复制、导入、还原或备份完成后退出。' }
          return
        }
        await store.flushLibrary()
        if (store.libraryError || store.tabs.some(tab => tab.pendingEdits || tab.savingEdits)) {
          event.preventDefault()
          exiting.value = true
        }
      }).then(stop => { unlisten = stop }).catch(cause => { alert.value = failure(cause) })
    } catch (cause) {
      alert.value = failure(cause)
    }
  }
  themeQuery.addEventListener('change', systemChanged)
  window.addEventListener('keydown', globalKey)
})
onBeforeUnmount(() => {
  clearInterval(backupTimer)
  unlisten?.()
  themeQuery.removeEventListener('change', systemChanged)
  window.removeEventListener('keydown', globalKey)
})
</script>

<template>
  <div class="desktop-shell">
    <header class="app-header">
      <div class="menubar">
        <div class="brand"><img src="/datapilot.png" width="22" height="22" alt="" /><span>DataPilot</span></div>
        <nav aria-label="主菜单">
          <button v-for="label in ['文件', '编辑', '查看', '工具', '窗口', '帮助']" :key="label" type="button"
            class="menubar-button" :class="{ on: menu?.id === label }" data-menu-trigger
            aria-haspopup="menu" :aria-expanded="menu?.id === label" @click="atButton($event, label, menuItems(label))">{{ label }}</button>
        </nav>
        <span class="spacer"></span>
        <button class="icon-button theme-switch" type="button" :title="activeTheme === 'dark' ? '切换到浅色' : '切换到深色'"
          :aria-label="activeTheme === 'dark' ? '切换到浅色' : '切换到深色'"
          @click="changeTheme(activeTheme === 'dark' ? 'light' : 'dark')"><AppIcon :name="activeTheme === 'dark' ? 'Sun' : 'Moon'" /></button>
      </div>
      <div v-if="!focusMode" class="toolbar" role="group" aria-label="主工具栏">
        <button type="button" class="button primary connect-button" data-menu-trigger aria-haspopup="menu"
          :aria-expanded="menu?.id === 'connect'" @click="atButton($event, 'connect', listConnections())">
          <AppIcon name="Plus" />连接<AppIcon name="ChevronDown" :size="13" />
        </button>
        <span class="toolbar-divider"></span>
        <template v-for="tool in tools" :key="tool.title">
          <span v-if="'separator' in tool" class="toolbar-divider"></span>
          <button type="button" class="toolbar-button" data-menu-trigger :disabled="!toolEnabled(tool)"
            :title="tool.title === '导入' ? '打开 SQL 文件' : tool.title" @click="toolClick(tool, $event)">
            <AppIcon :name="tool.icon" />{{ tool.title }}
          </button>
        </template>
        <span class="toolbar-divider"></span>
        <button class="toolbar-button" type="button" :disabled="!canRefresh" title="刷新 (F5)" @click="refresh()">
          <AppIcon name="RefreshCw" />刷新
        </button>
      </div>
    </header>

    <div ref="workspaceRoot" class="desktop-main" :class="{ 'without-explorer': !explorerVisible }"
      :style="{ '--sidebar-width': sidebarWidth + 'px' }">
      <template v-if="explorerVisible">
        <ExplorerTree ref="explorer" @copy-tables="prepareCopy" @create="atButton($event, 'tree-create', listConnections())"
          @activate="activate" @context="nodeContext" @failure="report" />
        <div class="splitter" role="separator" tabindex="0" aria-orientation="vertical" aria-label="调整资源管理器宽度"
          :aria-valuenow="sidebarWidth" :aria-valuemin="196" :aria-valuemax="460"
          @pointerdown="resize" @keydown.left.prevent="applyWidth(sidebarWidth - 12)" @keydown.right.prevent="applyWidth(sidebarWidth + 12)"></div>
      </template>
      <div class="work-pane">
        <div class="tabbar" @dblclick.self="newQuery()" role="tablist" aria-label="工作区标签页">
          <button type="button" role="tab" class="workspace-tab home-tab" :aria-selected="!store.active"
            :class="{ active: !store.active }" @click="store.active = ''"><AppIcon name="Monitor" :size="15" />工作区</button>
          <div v-for="tab in store.tabs" :key="tab.node.id" class="workspace-tab tab-wrap" :class="{ active: store.active === tab.node.id }"
            @mousedown.middle.prevent @auxclick.middle.prevent="!tab.pinned && store.closeTabs(item => item.node.id === tab.node.id)"
            draggable="true" @dragstart="movingTab = tab.node.id; $event.dataTransfer?.setData('text/plain', tab.node.id)"
            @dragend="movingTab = ''" @dragover="movingTab && $event.preventDefault()"
            @drop.prevent="store.moveTab(movingTab, tab.node.id); movingTab = ''" @contextmenu.prevent="tabContext(tab.node.id, $event)">
            <button type="button" role="tab" :aria-selected="store.active === tab.node.id" :title="[store.profileIndex.get(tab.node.profileId || tab.query?.profileId || '')?.name, tab.node.database || tab.query?.database, tab.node.schema, tab.title].filter(Boolean).join(' / ')"
              @click="store.active = tab.node.id"><AppIcon :name="tab.query ? 'Terminal' : tab.structure ? 'Columns3' : 'Folder'" :size="15" /><span>{{ tab.group ? tab.group+' · ' : '' }}{{ tab.title }}</span><span v-if="tab.pendingEdits" aria-label="未提交" title="未提交">●</span></button>
            <button v-if="tab.pinned" type="button" class="icon-button close-tab" title="取消固定" aria-label="取消固定" @click="store.togglePin(tab.node.id)"><AppIcon name="Pin" :size="13" /></button>
            <button v-else class="icon-button close-tab" type="button" :aria-label="'关闭 ' + tab.title" title="关闭标签页"
              @click="store.closeTabs(item => item.node.id === tab.node.id)"><AppIcon name="X" :size="13" /></button>
          </div>
          <button type="button" class="icon-button new-query-tab" title="新建查询 (Ctrl+N)" aria-label="新建查询" @click="newQuery()"><AppIcon name="Plus" /></button>
        </div>
        <WorkspaceContent v-if="!activeQuery && !store.activeTab?.gridOptions" :data-refresh="dataRefresh" @create="create" @activate="activate"
          @context="nodeContext" @structure="store.openStructure" @query="selectFrom" @create-table="createTableTarget" />
        <template v-for="tab in store.tabs" :key="tab.node.id">
          <WorkspaceContent v-if="tab.gridOptions && (tab.node.id === store.active || tab.pendingEdits || tab.savingEdits || tab.batchMode)"
            v-show="tab.node.id === store.active" :table-tab="tab" :data-refresh="dataRefresh"
            @activate="activate" @structure="store.openStructure" />
        </template>
        <div v-show="activeQuery" class="query-panes" :class="{ dual, stacked:dual && prefs.vertical }">
          <div v-if="dual" class="pane-bar splitter" role="separator" tabindex="0" aria-label="调整分屏比例"
            :aria-orientation="prefs.vertical?'horizontal':'vertical'" :aria-valuenow="prefs.ratio" aria-valuemin="25" aria-valuemax="75"
            @pointerdown="resizePanes" @dblclick="ratio(50)" @keydown.left.up.prevent="ratio(prefs.ratio-5)" @keydown.right.down.prevent="ratio(prefs.ratio+5)"></div>
          <QueryWorkspace v-for="tab in store.tabs.filter(t => t.query)" :key="tab.node.id"
            v-show="store.active === tab.node.id || (dual && [store.split, otherQuery].includes(tab.node.id))"
            :style="dual && tab.node.id===otherQuery ? {flex:'0 0 calc('+prefs.ratio+'% - 3px)'} : {}"
            :class="{ 'right-query': store.split === tab.node.id, 'focused-query': store.active === tab.node.id }"
            @focusin="store.active = tab.node.id" @pointerdown="store.active = tab.node.id"
            :state="tab.query!" :active="store.active === tab.node.id" :theme="activeTheme" :find-key="queryFind"
            @connect="start" @history="store.openQuery" />
        </div>
      </div>
    </div>

    <div v-if="store.libraryError" class="notification" role="alert">{{ store.libraryError }}</div>
    <div v-if="alert || store.startupError" class="notification" role="alert">
      <AppIcon name="CircleAlert" />
      <span><strong>{{ errorLabel((alert || store.startupError)!) }}</strong> · {{ (alert || store.startupError)?.message }}</span>
      <button v-if="alert" type="button" class="icon-button" aria-label="关闭提示" title="关闭提示" @click="alert = undefined"><AppIcon name="X" :size="14" /></button>
    </div>

    <footer class="statusbar">
      <span class="status-segment"><span class="state-dot" :class="store.onlineCount ? 'online' : 'offline'"></span>{{ store.onlineCount }} 个已连接</span>
      <span v-if="connecting" class="status-segment"><AppIcon name="LoaderCircle" class="spinning" :size="13" />{{ connecting }} 个正在连接</span>
      <span v-if="currentProfile" class="status-segment current-status" :title="currentProfile.name">
        {{ currentProfile.name }} · {{ stateNames[store.states[currentProfile.id] || 'offline'] }}
      </span>
      <span class="spacer"></span>
      <span v-if="notice" class="status-segment" :class="{ 'success-text': exportPath }" role="status" :title="exportPath">
        <AppIcon v-if="exportPath" name="Check" :size="13" />{{ notice }}
      </span>
      <span class="status-segment version">DataPilot {{ version }}</span>
    </footer>

    <BackupTools v-if="backupTools" :initial="contextNode?.profileId" :database="contextNode?.database" @close="backupTools = false" />
    <QueryDesigner v-if="objectTool === '图形化查询'" :initial="activeQuery?.profileId || contextNode?.profileId" :database="activeQuery?.database || contextNode?.database" @close="objectTool = ''" />
    <DatabaseTools v-else-if="databaseTools.includes(objectTool)" :mode="objectTool" :initial="activeQuery?.profileId || contextNode?.profileId" :database="activeQuery?.database || contextNode?.database" @close="objectTool = ''" />
    <ObjectTools v-else-if="objectTool" :mode="objectTool" :initial="contextNode?.profileId" :database="contextNode?.database" @close="objectTool = ''" />
    <RestoreDatabaseDialog v-if="restoreTarget" v-bind="restoreTarget" @busy="restoring = $event"
      @refresh="refreshRestore" @close="restoreTarget = undefined" />
    <DataTransfer v-if="transfer" @writing="writingImport = $event" :mode="transfer" :initial="contextNode?.profileId" :database="contextNode?.database" @close="transfer = ''" />
    <ActionMenu v-if="menu" :key="menu.id" :x="menu.x" :y="menu.y" :items="menu.items" @close="menu = undefined" />
    <ConnectionDialog v-if="connectionForm" :engine="connectionForm.engine" :profile="connectionForm.profile"
      :groups="groupNames" @close="connectionForm = undefined" />
    <AppDialog v-if="tableCopy" :title="`复制 ${tableCopy.tables.length} 张表`" compact :busy="!!copying"
      @dismiss="!copying && (tableCopy = undefined)">
      <form class="prompt-body" @submit.prevent="copyTables">
        <p class="muted">{{ copyPath(tableCopy.tables[0]) }} → <strong>{{ copyPath(tableCopy.target) }}</strong></p>
        <p class="copy-table-list">{{ tableCopy.tables.map(item => item.label).join('、') }}</p>
        <template v-if="copying">
          <p role="status">{{ withData ? '正在复制表结构和数据…' : '正在复制表结构…' }}</p>
          <progress class="export-progress" aria-label="复制进度" />
        </template>
        <p v-else-if="copyError" class="error-text" role="alert">{{ copyError }}</p>
        <template v-else>
          <label class="copy-option"><input v-model="withData" type="radio" name="copy-mode" :value="false">仅复制表结构</label>
          <label class="copy-option"><input v-model="withData" type="radio" name="copy-mode" :value="true">复制表结构和数据</label>
        </template>
        <p v-if="!tableCopy.target.schema" class="muted">MySQL 中断后可能保留已建表及非事务表数据。</p>
        <footer class="dialog-actions">
          <span class="spacer"></span>
          <button v-if="copying" class="button" type="button" @click="desktop.cancel(copying).catch(report)">取消复制</button>
          <button v-else-if="copyError" class="button primary" type="button" @click="tableCopy = undefined">关闭</button>
          <template v-else>
            <button class="button" type="button" @click="tableCopy = undefined">取消</button>
            <button class="button primary" type="submit">开始复制</button>
          </template>
        </footer>
      </form>
    </AppDialog>
    <CreateTableDialog v-if="tableForm" :engine="tableForm.engine" :profile-id="tableForm.profileId" :database="tableForm.database"
      :initial-schema="tableForm.node.schema" @close="tableForm = undefined" @created="tableCreated" />
    <ExportDatabaseDialog v-if="exportDialog" :backup="exportDialog === 'backup'" :profiles="onlineProfiles"
      :initial-id="toolbarExport?.id" :initial-database="toolbarExport?.target.database"
      @close="exportDialog = undefined" @export="scope => { exportDialog = undefined; void exportSql(scope) }" />
    <AppDialog v-if="store.closing.length || exiting" :title="writing ? '正在保存' : '未提交的表数据'" compact @dismiss="cancelClosing">
      <div class="prompt-body">
        <p v-if="store.libraryError" class="error-text">{{ store.libraryError }}</p>
        <p>{{ affectedTabs.map(tab => [store.profileIndex.get(tab.node.profileId || '')?.name, tab.node.database, tab.node.schema, tab.title].filter(Boolean).join(' / ')).join('、') }}</p>
        <p>{{ writing ? '请等待保存完成。' : exiting ? '放弃未提交的修改并退出？' : '放弃未提交的修改并关闭标签页？' }}</p>
        <footer class="dialog-actions">
          <span class="spacer"></span>
          <button class="button" autofocus @click="cancelClosing">返回</button>
          <button v-if="!writing" class="button danger" @click="discardAndClose">{{ exiting ? '放弃并退出' : '放弃并关闭' }}</button>
        </footer>
      </div>
    </AppDialog>
    <AppDialog v-if="exportProgress" title="导出进度" compact :busy="!!exporting" @dismiss="closeExportProgress">
      <div class="prompt-body">
        <template v-if="exporting">
          <p role="status">
            {{ cancellingExport ? '正在取消…' : exportProgress.phase === 'preparing' ? '正在准备导出…'
              : exportProgress.phase === 'finishing' ? '正在保存 SQL 文件…'
              : `已导出 ${exportProgress.completedTables} / ${exportProgress.totalTables} 张表 · ${exportProgress.rows} 行` }}
          </p>
          <progress class="export-progress" aria-label="导出进度"
            :max="exportProgress.phase === 'writing' ? exportProgress.totalTables : undefined"
            :value="exportProgress.phase === 'writing' ? exportProgress.completedTables : undefined" />
          <p v-if="exportProgress.phase === 'writing'" class="muted">{{ exportProgress.table }}</p>
        </template>
        <template v-else-if="notice">
          <p role="status">{{ notice }}</p>
          <p v-if="exportPath" class="muted">{{ exportPath }}</p>
        </template>
        <p v-if="exportError" class="error-text" role="alert">{{ exportError.message }}</p>
        <footer class="dialog-actions">
          <span class="spacer"></span>
          <button v-if="exporting" class="button" type="button" :disabled="cancellingExport" @click="cancelExport">取消导出</button>
          <button v-else class="button primary" type="button" @click="closeExportProgress">关闭</button>
        </footer>
      </div>
    </AppDialog>
    <ProfileFiles v-if="profileFiles" @close="profileFiles=false" />
    <AppDialog v-if="grouping" title="标签分组" @dismiss="grouping=''">
      <form class="prompt-body" @submit.prevent="applyGroup">
        <label>分组<input v-model="groupName" list="tab-groups" autofocus maxlength="40" placeholder="留空取消分组" /></label>
        <datalist id="tab-groups"><option v-for="g in tabGroups" :key="g" :value="g" /></datalist>
        <footer class="dialog-actions"><span class="spacer"></span><button class="button primary">确定</button></footer>
      </form>
    </AppDialog>
    <AppDialog v-if="editPrefs" title="SQL 编辑器设置" @dismiss="editPrefs=false">
      <div class="prompt-body">
        <div class="form-grid">
          <label>关键字<select v-model="prefs.keywordCase"><option value="upper">大写</option><option value="lower">小写</option><option value="preserve">保留原样</option></select></label>
          <label>缩进<select v-model="prefs.indent"><option v-for="n in [2,4,8]" :key="n" :value="n">{{ n }} 个空格</option></select></label>
          <label>执行当前 / 全部<select v-model="prefs.shortcut"><option value="Ctrl+Enter">Ctrl+Enter / Ctrl+Shift+Enter</option><option value="F8">F8 / Shift+F8</option></select></label>
        </div>
        <footer class="dialog-actions"><span class="spacer"></span><button class="button primary" @click="editPrefs=false">完成</button></footer>
      </div>
    </AppDialog>
    <AppDialog v-if="showFavorites" title="表收藏" @dismiss="showFavorites = false">
      <div class="prompt-body">
        <p v-if="favoriteError" class="error-text" role="alert">{{ errorLabel(favoriteError) }} · {{ favoriteError.message }}</p>
        <ul v-if="favorites.length" class="saved-items">
          <li v-for="item in favorites" :key="favoriteId(item)" class="favorite-item">
            <button class="saved-item" type="button" @click="openFavorite(item)">
              <strong>{{ item.name }}</strong>
              <span class="muted row-count">{{ store.profileIndex.get(item.profileId)?.name }} · {{ item.database }}{{ item.schema ? '.' + item.schema : '' }}</span>
            </button>
            <button type="button" class="icon-button" :disabled="savingFavorites" :aria-label="'取消收藏 ' + item.name"
              title="取消收藏" @click="toggleFavorite(item)"><AppIcon name="X" /></button>
          </li>
        </ul>
        <p v-else class="empty-rows">暂无收藏。右键表可添加。</p>
      </div>
    </AppDialog>
    <AppDialog v-if="prompt" :title="prompt.type === 'password' ? '打开连接' : prompt.type === 'remove' ? '移除连接' : '关于 DataPilot'"
      compact @dismiss="closePrompt">
      <form v-if="prompt.type === 'password'" class="prompt-body" @submit.prevent="submitPassword" autocomplete="off">
        <p>{{ prompt.profile?.name }} · {{ prompt.profile?.user }}@{{ prompt.profile?.host }}:{{ prompt.profile?.port }}</p>
        <label>密码<input v-model="password" type="password" autocomplete="new-password" autofocus /></label>
        <footer class="dialog-actions"><span class="spacer"></span><button class="button" type="button" @click="closePrompt">取消</button>
          <button class="button primary" type="submit">连接</button></footer>
      </form>
      <div v-else-if="prompt.type === 'remove'" class="prompt-body">
        <p>移除本地连接 <strong>{{ prompt.profile?.name }}</strong> 及其已保存凭据？</p>
        <footer class="dialog-actions"><span class="spacer"></span><button class="button" type="button" autofocus @click="closePrompt">取消</button>
          <button class="button danger" type="button" @click="run(remove)">移除</button></footer>
      </div>
      <div v-else class="prompt-body about-body">
        <img src="/datapilot.png" width="46" height="46" alt="" />
        <div><strong>DataPilot {{ version }}</strong><p>MySQL · SQL Server · PostgreSQL</p></div>
        <button class="button" type="button" @click="closePrompt">确定</button>
      </div>
    </AppDialog>
  </div>
</template>
