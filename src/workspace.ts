import { defineStore } from 'pinia'
import { computed, reactive, ref } from 'vue'
import { desktop } from './desktop'
import {
  engineKinds, failure, kinds, nodeId,
  type CatalogNode, type CatalogRequest, type Draft, type Failure,
  type Profile, type QueryHistoryItem, type QueryTabState, type Settings, type TreeRow, type WorkspaceTab,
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
  const catalogErrors = reactive<Record<string, Failure>>({})
  const requests = reactive<Record<string, string>>({})
  const expanded = reactive(new Set<string>())
  const selected = ref<string[]>([])
  const focused = ref('')
  const filter = ref('')
  const tabs = ref<WorkspaceTab[]>([])
  const closed = ref<WorkspaceTab[]>([])
  const queryHistory = ref<QueryHistoryItem[]>([])
  const active = ref('')
  const profileIndex = computed(() => new Map(profiles.value.map(profile => [profile.id, profile])))
  const onlineCount = computed(() => profiles.value.filter(profile => states[profile.id] === 'online').length)

  async function initialize() {
    if (started.value) return
    if (desktop.available()) {
      try {
        const data = await desktop.load()
        profiles.value = data.profiles
        settings.value = data.settings
        portable.value = data.portable
        for (const id of data.onlineIds ?? []) states[id] = 'online'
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
      const matches = showBranch || node.label.toLocaleLowerCase().includes(query)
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
      if (requests[node.id] === token) childrenCache[node.id] = resultNodes(node, names)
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
    for (const record of [childrenCache, catalogErrors, requests]) {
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

  async function disconnect(id: string) {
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
    await desktop.remove(id)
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
    if (query.sql.length > 65536) return
    const previous = queryHistory.value.filter(item =>
      item.profileId !== query.profileId || item.database !== query.database || item.sql !== query.sql)
    queryHistory.value = [{ ...query, id: crypto.randomUUID(), date: Date.now() }, ...previous].slice(0, 50)
  }

  function openStructure(node: CatalogNode) {
    const id = nodeId('structure', node.id)
    if (!tabs.value.some(tab => tab.node.id === id)) {
      tabs.value.push({ node: { ...node, id }, title: `${node.label} · 结构`, structure: true })
    }
    active.value = id
  }

  function closeTabs(predicate: (tab: WorkspaceTab, index: number) => boolean) {
    const oldIndex = tabs.value.findIndex(tab => tab.node.id === active.value)
    const removed = tabs.value.filter(predicate)
    if (!removed.length) return
    closed.value = [...removed, ...closed.value].slice(0, 20)
    tabs.value = tabs.value.filter((tab, index) => !predicate(tab, index))
    if (!tabs.value.some(tab => tab.node.id === active.value)) {
      active.value = tabs.value[Math.max(0, Math.min(oldIndex, tabs.value.length - 1))]?.node.id || ''
    }
  }

  function reopen() {
    const tab = closed.value.shift()
    if (!tab) return
    if (tab.query || tab.structure || tab.gridOptions) {
      if (!tabs.value.some(item => item.node.id === tab.node.id)) tabs.value.push(tab)
      active.value = tab.node.id
    } else openTab(tab.node)
  }

  function moveTab(id: string, before: string) {
    if (id === before) return
    const source = tabs.value.find(tab => tab.node.id === id)
    if (!source) return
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
    queryHistory, rememberQuery,
    profiles, settings, portable, started, startupError, states, connectionErrors, pending, catalogErrors,
    requests, selected, focused, filter, tree, tabs, closed, active, activeTab, currentNode,
    profileIndex, onlineCount, initialize, connection, categories, children, select, load, refresh, setExpanded,
    isExpanded, findNode, open, disconnect, saveProfile, copyProfile, removeProfile, moveProfile,
    openTab, openQuery, openStructure, closeTabs, reopen, moveTab, applySettings,
  }
})
