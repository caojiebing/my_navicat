import { defineStore } from 'pinia'
import { computed, reactive, ref, watch, onScopeDispose } from 'vue'
import { tasks } from './backup'
import { desktop } from './desktop'
import {
  engineKinds, failure, kinds, nodeId,
  type CatalogNode, type CatalogRequest, type Draft, type Failure,
  type Profile, type QueryHistoryItem, type SavedQuery, type QueryTabState, type Settings, type TreeRow, type WorkspaceTab,
} from './model'

type ConnectionState = 'connecting' | 'online' | 'offline' | 'failed'

export const useWorkspace = defineStore('workspace', () => {
  const profiles = ref<Profile[]>([])
  const settings = ref<Settings>({ theme: 'system', sidebarWidth: 264 })
  const portable = ref(false)
  const started = ref(false)
  const startupError = ref<Failure>()
  const states = reactive<Record<string, ConnectionState>>({})
  const connectionErrors = reactive<Record<string, Failure>>({})
  const pending = reactive<Record<string, string>>({})
  const childrenCache = reactive<Record<string, CatalogNode[]>>({})
  const infoErrors = reactive<Record<string, Failure>>({})
  const catalogErrors = reactive<Record<string, Failure>>({})
  const requests = reactive<Record<string, string>>({})
  const expanded = reactive(new Set<string>())
  const selected = ref<string[]>([])
  const draggedTables = ref<CatalogNode[]>([])

  function draggableTable(node: CatalogNode) {
    const id = node.profileId || ''
    const engine = profileIndex.value.get(id)?.engine
    return node.level === 'object' && node.kind === 'table' && states[id] === 'online'
      && (engine === 'mysql' || engine === 'sqlServer')
  }

  function dragTables(event: DragEvent, node: CatalogNode, selection: CatalogNode[]) {
    if (!event.dataTransfer || !draggableTable(node)) return
    const list = selection.some(item => item.id === node.id) ? selection : [node]
    if (list.some(item => !draggableTable(item) || item.parentId !== node.parentId)) {
      event.preventDefault()
      return
    }
    draggedTables.value = list
    event.dataTransfer.effectAllowed = 'copy'
    event.dataTransfer.setData('application/x-datapilot-tables', node.id)
  }

  function canDropTables(node: CatalogNode) {
    const source = draggedTables.value[0]
    const id = node.profileId || ''
    return !!source && draggableTable(source) && !!node.database && states[id] === 'online'
      && (node.level === 'database' || node.level === 'schema' || node.level === 'category' && node.kind === 'table')
      && (source.profileId !== id || source.database !== node.database)
      && profileIndex.value.get(source.profileId!)?.engine === profileIndex.value.get(id)?.engine
  }

  const focused = ref('')
  const filter = ref('')
  const tabs = ref<WorkspaceTab[]>([])
  const closed = ref<WorkspaceTab[]>([])
  const diagrams = ref<Record<string,Record<string,{x:number;y:number}>>>({})
  const queryHistory = ref<QueryHistoryItem[]>([])
  const savedQueries = ref<SavedQuery[]>([])
  const recordHistory = ref(true)
  const libraryError = ref('')
  const preferences = ref({
    vertical:false, ratio:50, indent:2, keywordCase:'upper' as 'upper'|'lower'|'preserve',
    shortcut:'Ctrl+Enter', mappings:{} as Record<string,{columns:string[]; emptyNull:boolean}>,
  })
  const split = ref('')
  const active = ref('')
  const layout = computed(() => tabs.value.filter(t => t.query?.sql.trim()).map(t => ({
    group:t.group, pinned: !!t.pinned, split: t.node.id === split.value, active: t.node.id === active.value,
  })))
  watch(() => tabs.value.map(t => t.node.id), ids => {
    if (!ids.includes(split.value)) split.value = ''
  })
  const drafts = computed(() => tabs.value.flatMap(tab => tab.query?.sql.trim() ? [
    { profileId: tab.query.profileId, database: tab.query.database, sql: tab.query.sql },
  ] : []))
  let timer: ReturnType<typeof setTimeout> | undefined
  let writing = Promise.resolve()
  let libraryReady = false
  let revision = 0
  let written = 0

  function flushLibrary() {
    clearTimeout(timer)
    if (!libraryReady) return Promise.resolve()
    writing = writing.then(async () => {
      if (written === revision) return
      const version = revision
      try {
        await desktop.saveLibrary(JSON.stringify({
          version: 1, preferences:preferences.value, diagrams: diagrams.value, backups: tasks.value.map(({ id, database, time, last }) => ({ id, database, time, last })), layout: layout.value, drafts: drafts.value, history: queryHistory.value,
          saved: savedQueries.value, record: recordHistory.value,
        }))
        written = version
        libraryError.value = ''
      } catch (cause) {
        libraryError.value = '查询库保存失败 · ' + failure(cause).message
      }
    })
    return writing
  }
  watch([drafts, preferences, diagrams, tasks, layout, queryHistory, savedQueries, recordHistory], () => {
    if (!libraryReady) return
    revision++
    clearTimeout(timer)
    timer = setTimeout(flushLibrary, 500)
  }, { deep: true, flush: 'sync' })
  onScopeDispose(() => clearTimeout(timer))

  async function restoreLibrary() {
    try {
      const raw = await desktop.loadLibrary()
      if (raw) {
        const data = JSON.parse(raw)
        if (data.version !== 1 || ![data.saved, data.history, data.drafts].every(items =>
          Array.isArray(items) && items.every(q => typeof q.sql === 'string' && typeof q.profileId === 'string' && typeof q.database === 'string'))) {
          throw new Error('文件格式无效')
        }
        if (Array.isArray(data.backups)) tasks.value = data.backups.filter((t: unknown) =>
          t && typeof t === 'object' && 'id' in t && typeof t.id === 'string' &&
          'database' in t && typeof t.database === 'string' && 'time' in t && typeof t.time === 'string')
        if (data.preferences) Object.assign(preferences.value,data.preferences)
        if (data.diagrams && typeof data.diagrams === 'object') diagrams.value = data.diagrams
        queryHistory.value = data.history
        savedQueries.value = data.saved
        recordHistory.value = data.record !== false
        let selected = ''
        for (const [i,item] of data.drafts.entries()) {
          openQuery(item)
          const state = data.layout?.[i]
          if (typeof state?.group==='string') tabs.value[tabs.value.length-1].group = state.group
          if (state?.pinned) tabs.value[tabs.value.length - 1].pinned = true
          if (state?.split) split.value = active.value
          if (state?.active) selected = active.value
        }
        if (selected) active.value = selected
      }
      libraryReady = true
    } catch (cause) {
      libraryError.value = '查询库读取失败，已暂停自动保存 · ' + failure(cause).message
    }
  }

  const profileIndex = computed(() => new Map(profiles.value.map(profile => [profile.id, profile])))
  const onlineCount = computed(() => profiles.value.filter(profile => states[profile.id] === 'online').length)

  async function initialize(detached=false) {
    if (started.value) return
    if (desktop.available()) {
      try {
        const data = await desktop.load()
        profiles.value = data.profiles
        settings.value = data.settings
        portable.value = data.portable
        for (const id of data.onlineIds ?? []) states[id] = 'online'
        if (!detached) await restoreLibrary()
      } catch (error) {
        startupError.value = failure(error)
      }
    }
    started.value = true
  }

  function connection(profile: Profile): CatalogNode {
    return {
      level: 'connection', id: nodeId('connection', profile.id), label: profile.name,
      profileId: profile.id, group: profile.group,
      parentId: nodeId('group', profile.group),
    }
  }

  const roots = computed(() => {
    const groups = new Map<string, CatalogNode[]>()
    for (const profile of profiles.value) {
      const entries = groups.get(profile.group) || []
      entries.push(connection(profile))
      groups.set(profile.group, entries)
    }
    return Array.from(groups, ([name, children]) => ({
      node: { id: nodeId('group', name), label: name || '连接', level: 'group', group: name } as CatalogNode,
      children,
    }))
  })

  function categories(node: CatalogNode): CatalogNode[] {
    const profile = profileIndex.value.get(node.profileId || '')
    if (!profile) return []
    return engineKinds[profile.engine].map(kind => ({
      level: 'category', id: nodeId(node.id, kind), label: kinds[kind], parentId: node.id,
      profileId: node.profileId, database: node.database, schema: node.schema, kind,
    }))
  }

  function children(node: CatalogNode): CatalogNode[] {
    if (node.level === 'group') return roots.value.find(root => root.node.id === node.id)?.children || []
    if (node.level === 'schema') return categories(node)
    if (node.level === 'database' && profileIndex.value.get(node.profileId || '')?.engine === 'mysql') {
      return categories(node)
    }
    return childrenCache[node.id] || []
  }

  const collapsedGroups = reactive(new Set<string>())
  function isExpanded(node: CatalogNode) {
    return node.level === 'group' ? !collapsedGroups.has(node.id) : expanded.has(node.id)
  }

  const tree = computed(() => {
    const query = filter.value.trim().toLocaleLowerCase()
    const result: TreeRow[] = []
    function append(node: CatalogNode, depth: number, showBranch: boolean) {
      const profile = node.level==='connection' ? profileIndex.value.get(node.profileId!) : undefined
      const matches = !!profile && [profile.host,profile.user,profile.database].some(s=>s?.toLocaleLowerCase().includes(query)) || showBranch || node.label.toLocaleLowerCase().includes(query)
        || !!node.info?.comment?.toLocaleLowerCase().includes(query)
      const open = query ? true : isExpanded(node)
      const position = result.length
      result.push({ node, depth, open })
      if (open) {
        for (const child of children(node)) append(child, depth + 1, matches)
      }
      if (!matches && result.length === position + 1) result.pop()
    }
    for (const { node } of roots.value) append(node, 1, !query)
    return result
  })

  const currentNode = computed(() => tree.value.find(row => row.node.id === focused.value)?.node)
  const activeTab = computed(() => tabs.value.find(tab => tab.node.id === active.value))

  function select(node: CatalogNode, keys?: { ctrlKey?: boolean; metaKey?: boolean; shiftKey?: boolean }) {
    const anchor = focused.value
    focused.value = node.id
    if (keys?.shiftKey) {
      const ids = tree.value.map(({ node }) => node.id)
      const from = ids.indexOf(anchor)
      const to = ids.indexOf(node.id)
      if (from >= 0 && to >= 0) {
        selected.value = ids.slice(Math.min(from, to), Math.max(from, to) + 1)
        return
      }
    }
    if (keys?.ctrlKey || keys?.metaKey) {
      selected.value = selected.value.includes(node.id)
        ? selected.value.filter(id => id !== node.id) : [...selected.value, node.id]
    } else {
      selected.value = [node.id]
    }
  }

  function makeRequest(node: CatalogNode): CatalogRequest | undefined {
    if (node.level === 'connection') return { level: 'databases' }
    if (node.level === 'database' && node.database && profileIndex.value.get(node.profileId || '')?.engine !== 'mysql') {
      return { level: 'schemas', database: node.database }
    }
    if (node.level === 'category' && node.database && node.kind) {
      return { level: 'objects', database: node.database, schema: node.schema ?? null, kind: node.kind }
    }
  }

  function resultNodes(node: CatalogNode, names: string[]): CatalogNode[] {
    return names.map(label => {
      const id = nodeId(node.id, label)
      const base = { ...node, id, label, parentId: node.id }
      if (node.level === 'connection') return { ...base, level: 'database', database: label }
      if (node.level === 'database') return { ...base, level: 'schema', schema: label }
      return { ...base, level: 'object' }
    })
  }

  async function enrichTables(node: CatalogNode, list: CatalogNode[]) {
    if (!node.profileId || !node.database || !list.length) return
    try {
      const rows = await desktop.tableInfo(node.profileId, node.database, node.schema ?? null)
      if (childrenCache[node.id] !== list) return
      const byName = new Map(rows.map(row => [row.name, row]))
      for (const child of list) child.info = byName.get(child.label)
    } catch (error) {
      if (childrenCache[node.id] === list) infoErrors[node.id] = failure(error)
    }
  }

  async function load(node: CatalogNode, force = false) {
    const request = makeRequest(node)
    const id = node.profileId
    if (!request || !id || states[id] !== 'online' || requests[node.id]) return
    if (!force && childrenCache[node.id]) return
    const token = crypto.randomUUID()
    requests[node.id] = token
    delete catalogErrors[node.id]
    try {
      const names = await desktop.catalog(id, request)
      if (requests[node.id] === token) {
        childrenCache[node.id] = resultNodes(node, names)
        delete infoErrors[node.id]
        if (node.level === 'category' && node.kind === 'table') void enrichTables(node, childrenCache[node.id])
      }
    } catch (error) {
      if (requests[node.id] === token) catalogErrors[node.id] = failure(error)
    } finally {
      if (requests[node.id] === token) delete requests[node.id]
    }
  }

  async function setExpanded(node: CatalogNode, open: boolean) {
    if (node.level === 'group') {
      open ? collapsedGroups.delete(node.id) : collapsedGroups.add(node.id)
    } else if (node.level !== 'object') {
      if (open) {
        expanded.add(node.id)
        await load(node)
      } else {
        expanded.delete(node.id)
      }
    }
  }

  async function refresh(node: CatalogNode) {
    if (makeRequest(node)) {
      await load(node, true)
    } else if (node.level === 'database' || node.level === 'schema') {
      const loaded = children(node).filter(child => childrenCache[child.id] || expanded.has(child.id))
      if (loaded.length) {
        await Promise.all(loaded.map(child => load(child, true)))
      } else if (node.parentId) {
        const parent = findNode(node.parentId)
        if (parent) await load(parent, true)
      }
    }
  }

  function findNode(id: string): CatalogNode | undefined {
    return tree.value.find(row => row.node.id === id)?.node
  }

  function clearCatalog(id: string) {
    const root = nodeId('connection', id)
    function belongs(key: string): boolean {
      if (key === root) return true
      const [parent] = JSON.parse(key) as string[]
      return parent.startsWith('[') && belongs(parent)
    }
    for (const key of expanded) if (belongs(key)) expanded.delete(key)
    for (const record of [childrenCache, catalogErrors, infoErrors, requests]) {
      for (const key of Object.keys(record)) if (belongs(key)) delete record[key]
    }
  }

  async function open(profile: Profile, password: string | null) {
    if (states[profile.id] === 'connecting' || states[profile.id] === 'online') return
    const requestId = crypto.randomUUID()
    pending[profile.id] = requestId
    states[profile.id] = 'connecting'
    delete connectionErrors[profile.id]
    try {
      await desktop.open(profile.id, requestId, password)
      if (pending[profile.id] !== requestId) return
      states[profile.id] = 'online'
      await setExpanded(connection(profile), true)
    } catch (error) {
      if (pending[profile.id] !== requestId) return
      const cause = failure(error)
      states[profile.id] = cause.kind === 'cancelled' ? 'offline' : 'failed'
      if (cause.kind !== 'cancelled') connectionErrors[profile.id] = cause
    } finally {
      if (pending[profile.id] === requestId) delete pending[profile.id]
    }
  }

  function requireCleanProfile(id: string) {
    if (tabs.value.some(tab => tab.node.profileId === id && (tab.pendingEdits || tab.savingEdits))) {
      throw new Error('此连接有未提交的表数据，请先保存或放弃修改')
    }
  }

  async function disconnect(id: string) {
    requireCleanProfile(id)
    await desktop.close(id)
    resetConnection(id)
  }

  function resetConnection(id: string) {
    delete pending[id]
    delete connectionErrors[id]
    states[id] = 'offline'
    clearCatalog(id)
  }

  async function saveProfile(draft: Draft) {
    if (draft.id) requireCleanProfile(draft.id)
    const profile = await desktop.save(draft)
    const index = profiles.value.findIndex(item => item.id === profile.id)
    if (index === -1) profiles.value.push(profile)
    else {
      profiles.value[index] = profile
      resetConnection(profile.id)
      closeTabs(tab => tab.node.profileId === profile.id)
      closed.value = closed.value.filter(tab => tab.node.profileId !== profile.id)
    }
    collapsedGroups.delete(nodeId('group', profile.group))
    select(connection(profile))
    return profile
  }

  async function copyProfile(id: string) {
    const profile = await desktop.copy(id)
    profiles.value.push(profile)
    collapsedGroups.delete(nodeId('group', profile.group))
    select(connection(profile))
  }

  async function removeProfile(id: string) {
    requireCleanProfile(id)
    await desktop.remove(id)
    tasks.value = tasks.value.filter(task => task.id !== id)
    resetConnection(id)
    delete states[id]
    profiles.value = profiles.value.filter(item => item.id !== id)
    closeTabs(tab => tab.node.profileId === id)
    closed.value = closed.value.filter(tab => tab.node.profileId !== id)
    if (!findNode(focused.value)) {
      focused.value = ''
      selected.value = []
    }
  }

  async function moveGroup(group:string,before:string) {
    const groups = [...new Set(profiles.value.map(p=>p.group))]
    if (group===before || !groups.includes(group) || !groups.includes(before)) return
    const target = groups.indexOf(before)
    groups.splice(groups.indexOf(group),1)
    groups.splice(target,0,group)
    const order = groups.flatMap(g=>profiles.value.filter(p=>p.group===g).map(p=>p.id))
    profiles.value = await desktop.reorder(order,profiles.value[0].id,profiles.value[0].group)
  }

  async function moveProfile(id: string, target: CatalogNode) {
    if (target.profileId === id || (target.level !== 'connection' && target.level !== 'group')) return
    const order = profiles.value.map(profile => profile.id).filter(profileId => profileId !== id)
    const index = target.profileId ? order.indexOf(target.profileId) : order.length
    order.splice(index < 0 ? order.length : index, 0, id)
    profiles.value = await desktop.reorder(order, id, target.group || '')
    collapsedGroups.delete(nodeId('group', target.group || ''))
    const profile = profileIndex.value.get(id)
    if (profile && focused.value === connection(profile).id) select(connection(profile))
  }

  function openTab(node: CatalogNode) {
    if (!tabs.value.some(tab => tab.node.id === node.id)) {
      const gridOptions = node.level === 'object' && node.kind === 'table' ? {} : undefined
      tabs.value.push({ node, title: node.label, gridOptions })
    }
    active.value = node.id
    if (node.level === 'category') void load(node)
  }

  let queryNumber = 0
  function openQuery(query: QueryTabState) {
    const number = ++queryNumber
    const node: CatalogNode = { id: nodeId('query', String(number)), label: `查询 ${number}`, level: 'query' }
    tabs.value.push({ node, title: node.label, query })
    active.value = node.id
  }

  function rememberQuery(query: QueryTabState) {
    if (!recordHistory.value || query.sql.length > 65536) return
    const prior = queryHistory.value.find(item =>
      item.profileId === query.profileId && item.database === query.database && item.sql === query.sql)
    const id = prior?.id ?? crypto.randomUUID()
    const item = { ...query, id, date: Date.now(), timings: prior?.timings ?? [] }
    queryHistory.value = [item,...queryHistory.value.filter(q => q.id !== id)].slice(0, 50)
    return id
  }

  function recordDuration(id: string, ms: number) {
    if (!recordHistory.value || !Number.isFinite(ms) || ms < 0) return
    const item = queryHistory.value.find(q => q.id === id)
    if (item) item.timings = [ms,...(item.timings ?? [])].slice(0,20)
  }

  function openStructure(node: CatalogNode) {
    const id = nodeId('structure', node.id)
    if (!tabs.value.some(tab => tab.node.id === id)) {
      tabs.value.push({ node: { ...node, id }, title: `${node.label} · 结构`, structure: true })
    }
    active.value = id
  }

  const closing = ref<string[]>([])
  function confirmClose() {
    const ids = new Set(closing.value)
    closing.value = []
    closeTabs(tab => ids.has(tab.node.id), true)
  }

  function closeTabs(predicate: (tab: WorkspaceTab, index: number) => boolean, discard = false) {
    const oldIndex = tabs.value.findIndex(tab => tab.node.id === active.value)
    const removed = tabs.value.filter(predicate)
    if (!removed.length) return
    if (removed.some(tab => tab.savingEdits || (tab.pendingEdits && !discard))) {
      closing.value = removed.map(tab => tab.node.id)
      return
    }
    for (const tab of removed) {
      delete tab.batchMode
      delete tab.pendingEdits
      delete tab.savingEdits
    }
    closed.value = [...removed, ...closed.value].slice(0, 20)
    tabs.value = tabs.value.filter((tab, index) => !predicate(tab, index))
    if (!tabs.value.some(tab => tab.node.id === active.value)) {
      active.value = tabs.value[Math.max(0, Math.min(oldIndex, tabs.value.length - 1))]?.node.id || ''
    }
  }

  function reopen() {
    const tab = closed.value.shift()
    if (!tab) return
    if (tab.pinned || tab.query || tab.structure || tab.gridOptions) {
      if (!tabs.value.some(item => item.node.id === tab.node.id)) {
        if (tab.pinned) tabs.value.unshift(tab)
        else tabs.value.push(tab)
      }
      if (tab.node.level === 'category') void load(tab.node)
      active.value = tab.node.id
    } else openTab(tab.node)
  }

  function togglePin(id: string) {
    const tab = tabs.value.find(item => item.node.id === id)
    if (!tab) return
    tab.pinned = !tab.pinned
    tabs.value.sort((a, b) => Number(!!b.pinned) - Number(!!a.pinned))
  }

  function closeUnpinned(from = 0, to = tabs.value.length) {
    closeTabs((tab, index) => !tab.pinned && index >= from && index < to)
  }

  function moveTab(id: string, before: string) {
    if (id === before) return
    const source = tabs.value.find(tab => tab.node.id === id)
    if (!source || !!source.pinned !== !!tabs.value.find(tab => tab.node.id === before)?.pinned) return
    const order = tabs.value.filter(tab => tab.node.id !== id)
    const target = order.findIndex(tab => tab.node.id === before)
    if (target !== -1) order.splice(target, 0, source)
    else order.push(source)
    tabs.value = order
  }

  let lastSettingsWrite = Promise.resolve()
  function applySettings(value: Settings) {
    settings.value = value
    if (!desktop.available()) return Promise.resolve()
    const write = lastSettingsWrite.then(() => desktop.settings(value))
    lastSettingsWrite = write.then(() => undefined, () => undefined)
    return write
  }

  return {
    preferences, diagrams, queryHistory, rememberQuery, recordDuration, savedQueries, recordHistory, libraryError, flushLibrary,
    profiles, settings, portable, started, startupError, states, connectionErrors, pending, catalogErrors, infoErrors,
    draggedTables, draggableTable, dragTables, canDropTables,
    requests, selected, focused, filter, tree, tabs, closed, active, split, activeTab, currentNode,
    profileIndex, onlineCount, initialize, connection, categories, children, select, load, refresh, setExpanded,
    isExpanded, findNode, open, disconnect, saveProfile, copyProfile, removeProfile, moveProfile, moveGroup,
    openTab, openQuery, openStructure, closeTabs, closing, confirmClose, reopen, togglePin, closeUnpinned, moveTab, applySettings,
  }
})
