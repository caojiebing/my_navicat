<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { engineList, engines, errorLabel, kinds, objectIcons, type CatalogNode, type Engine, type WorkspaceTab } from '../model'
import { useWorkspace } from '../workspace'
import ObjectInspector from './ObjectInspector.vue'
import AppIcon from './AppIcon.vue'
import EngineLogo from './EngineLogo.vue'
import TableData from './TableData.vue'
import TableStructure from './TableStructure.vue'
import ViewDetails from './ViewDetails.vue'

const props = defineProps<{ dataRefresh: number; tableTab?: WorkspaceTab }>()
function pending(changed: boolean, saving: boolean, batch: boolean) {
  const tab = props.tableTab
  if (tab) {
    tab.batchMode = batch
    tab.pendingEdits = changed
    tab.savingEdits = saving
  }
}

const emit = defineEmits<{
  create: [engine: Engine]
  activate: [node: CatalogNode]
  context: [node: CatalogNode, x: number, y: number]
  structure: [node: CatalogNode]
  query: [node: CatalogNode]
  'create-table': [node: CatalogNode]
}>()
const store = useWorkspace()
const tab = computed(() => props.tableTab ?? store.activeTab)
const node = computed(() => tab.value?.node)
const profile = computed(() => store.profileIndex.get(node.value?.profileId || ''))
const search = ref('')
const ascending = ref(true)
const tables = computed(() => node.value?.level === 'category' && node.value.kind === 'table')
const inspector = ref(false)
const width = ref(280)
function setWidth(value: number) {
  width.value = Math.max(236, Math.min(460, Math.round(value)))
}
function resizePanel(event: PointerEvent) {
  const handle = event.currentTarget as HTMLElement
  if (handle.hasPointerCapture(event.pointerId)) {
    setWidth(handle.parentElement!.getBoundingClientRect().right - event.clientX)
  }
}
const headings = { name: '名称', comment: '备注', rows: '估算行数', bytes: '占用空间', created: '创建时间' }
type SortKey = keyof typeof headings
const sortKey = ref<SortKey>('name')
const columns = computed(() => (Object.keys(headings) as SortKey[]).filter(key =>
  key !== 'created' || profile.value?.engine !== 'postgres'))
const collator = new Intl.Collator('zh-CN', { numeric: true })
function sort(key: SortKey) {
  ascending.value = key === sortKey.value ? !ascending.value : true
  sortKey.value = key
}
function size(bytes?: string | null) {
  if (bytes == null) return '—'
  const value = Number(bytes)
  const unit = Math.min(4, Math.floor(Math.log(Math.max(value, 1)) / Math.log(1024)))
  return (value / 1024 ** unit).toLocaleString('zh-CN', { maximumFractionDigits: 2 }) + ' ' + ['B', 'KB', 'MB', 'GB', 'TB'][unit]
}
const selected = ref('')
const selection = ref<string[]>([])
let anchor = ''
const grid = ref<HTMLElement>()
const scroll = ref(0)
const rowHeight = 31
const windowSize = 100
const children = computed(() => {
  if (!node.value || !profile.value || store.states[profile.value.id] !== 'online') return []
  const query = search.value.trim().toLocaleLowerCase()
  const result = store.children(node.value).filter(child => child.label.toLocaleLowerCase().includes(query)
    || child.info?.comment?.toLocaleLowerCase().includes(query))
  const key = sortKey.value
  return result.sort((a, b) => {
    const left = key === 'name' ? a.label : a.info?.[key]
    const right = key === 'name' ? b.label : b.info?.[key]
    if (!left || !right) return Number(!left) - Number(!right)
    return collator.compare(left, right) * (ascending.value ? 1 : -1)
  })
})
const inspected = computed(() => children.value.find(item => item.id === selected.value) ?? children.value[0])
const start = computed(() => Math.max(0, Math.floor(scroll.value / rowHeight) - 8))
const shown = computed(() => children.value.slice(start.value, start.value + windowSize))
const topGap = computed(() => start.value * rowHeight)
const endGap = computed(() => Math.max(children.value.length - start.value - shown.value.length, 0) * rowHeight)
const catalogError = computed(() => node.value && store.catalogErrors[node.value.id])
const canCreateTable = computed(() => !!node.value?.database && !!profile.value
  && (node.value.level === 'database' || node.value.level === 'schema' || node.value.kind === 'table' && node.value.level === 'category'))

watch(() => node.value?.id, () => {
  search.value = ''
  selected.value = ''
  selection.value = []
  anchor = ''
  sortKey.value = 'name'
  ascending.value = true
})
watch(search, () => {
  selected.value = ''
  selection.value = []
  anchor = ''
})
watch([search, sortKey, ascending, () => children.value.length], () => {
  if (grid.value) grid.value.scrollTop = 0
  scroll.value = 0
})

function choose(child: CatalogNode, event: MouseEvent) {
  selected.value = child.id
  if (tables.value && event.shiftKey) {
    const ids = children.value.map(item => item.id)
    const from = ids.indexOf(anchor), to = ids.indexOf(child.id)
    if (from >= 0) {
      selection.value = ids.slice(Math.min(from, to), Math.max(from, to) + 1)
      return
    }
  }
  anchor = child.id
  if (tables.value && (event.ctrlKey || event.metaKey)) {
    selection.value = selection.value.includes(child.id)
      ? selection.value.filter(id => id !== child.id) : [...selection.value, child.id]
  } else selection.value = [child.id]
}

function drag(event: DragEvent, child: CatalogNode) {
  const ids = new Set(selection.value)
  store.dragTables(event, child, children.value.filter(item => ids.has(item.id)))
}

function pick(child: CatalogNode) {
  if (child.level !== 'object') emit('activate', child)
}

function objectMenu(event: KeyboardEvent, child: CatalogNode) {
  event.preventDefault()
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect()
  emit('context', child, rect.left, rect.bottom)
}
</script>

<template>
  <main class="work-content">
    <div v-if="!node" class="home">
      <div class="home-header">
        <img src="/datapilot.png" width="46" height="46" alt="" />
        <div>
          <h1>{{ store.profiles.length ? '数据库工作区' : '建立数据库连接' }}</h1>
          <p>{{ store.profiles.length ? '从资源管理器打开连接，浏览数据库对象。' : '选择数据库类型，添加第一个连接。' }}</p>
        </div>
      </div>
      <section class="start-panel" aria-label="数据库类型">
        <header><span>新建连接</span><span class="start-column">默认端口</span></header>
        <button v-for="engine in engineList" :key="engine" class="engine-option" @click="emit('create', engine)" type="button">
          <EngineLogo :engine="engine" />
          <strong>{{ engines[engine].name }}</strong>
          <span class="engine-port">{{ engines[engine].port }}</span>
          <AppIcon name="ArrowUpRight" :size="15" />
        </button>
      </section>
    </div>
    <template v-else>
      <header class="object-header">
        <div class="object-path">
          <span v-if="profile">{{ profile.name }}</span>
          <template v-for="segment in [node.database, node.schema].filter(Boolean)" :key="segment">
            <AppIcon name="ChevronRight" :size="13" /><span>{{ segment }}</span>
          </template>
        </div>
        <h1><AppIcon :name="node.kind ? objectIcons[node.kind] : 'FolderOpen'" :size="19" />{{ node.label }}</h1>
      </header>
      <div v-if="profile && store.states[profile.id] !== 'online'" class="workspace-empty">
        <AppIcon name="Unplug" :size="24" />
        <span>连接已断开</span>
        <button type="button" class="button" @click="emit('activate', store.connection(profile))">打开连接</button>
      </div>
      <template v-else-if="node.level === 'object' && node.kind === 'table' && node.database && profile">
        <TableStructure v-if="tab?.structure"
          :key="node.id" :profile-id="profile.id" :engine="profile.engine"
          :table="{ database: node.database, schema: node.schema ?? null, name: node.label }"
          :refresh-key="dataRefresh" />
        <TableData v-else :key="node.id" :profile-id="profile.id"
          :table="{ database: node.database, schema: node.schema ?? null, name: node.label }"
          :refresh-key="dataRefresh" :active="node.id === store.active" :grid-options="tab?.gridOptions" @pending="pending" @structure="emit('structure', node)" />
      </template>
      <ViewDetails v-else-if="node.level === 'object' && (node.kind === 'view' || node.kind === 'materializedView') && node.database && profile"
        :key="node.id" :profile-id="profile.id" :refresh-key="dataRefresh"
        :view="{ database: node.database, schema: node.schema ?? null, name: node.label }"
        @query="emit('query', node!)" />
      <div v-else-if="node.level === 'object'" class="object-details">
        <dl>
          <div><dt>对象名称</dt><dd>{{ node.label }}</dd></div>
          <div><dt>对象类型</dt><dd>{{ kinds[node.kind || 'table'] }}</dd></div>
          <div><dt>数据库</dt><dd>{{ node.database }}</dd></div>
          <div v-if="node.schema"><dt>架构</dt><dd>{{ node.schema }}</dd></div>
        </dl>
      </div>
      <template v-else>
        <div class="object-actions">
          <label class="field-search"><AppIcon name="Search" :size="14" /><input v-model="search" type="search" :placeholder="tables ? '搜索表名或备注' : '筛选对象'" aria-label="筛选当前对象" /></label>
          <button class="icon-button" type="button" aria-label="刷新对象" title="刷新对象 (F5)"
            :disabled="!!store.requests[node.id]" @click="store.refresh(node)"><AppIcon name="RefreshCw" /></button>
          <span v-if="store.infoErrors[node.id]" role="status" :title="store.infoErrors[node.id].message">统计不可用</span>
          <span class="spacer"></span>
          <button v-if="tables" class="icon-button" title="表信息" aria-label="表信息" :aria-pressed="inspector"
            @click="inspector = !inspector"><AppIcon name="PanelRight" /></button>
          <span class="muted row-count">{{ children.length }} 个对象</span>
          <button v-if="canCreateTable" class="toolbar-button" type="button" @click="emit('create-table', node)">
            <AppIcon name="Plus" />新建表
          </button>
        </div>
        <div v-if="catalogError" class="inline-error" role="alert">
          <AppIcon name="CircleAlert" />
          <span><strong>{{ errorLabel(catalogError) }}</strong> · {{ catalogError.message }}</span>
          <button class="button" type="button" @click="store.load(node, true)">重试</button>
        </div>
        <div v-else-if="store.requests[node.id] && !children.length" class="workspace-empty" role="status">
          <AppIcon name="LoaderCircle" class="spinning" />正在加载对象
        </div>
        <div v-else class="catalog-layout">
        <div ref="grid" class="object-scroll" @scroll.passive="scroll = ($event.currentTarget as HTMLElement).scrollTop">
          <table class="object-table" :class="{ 'table-list': tables }" :aria-rowcount="children.length + 1">
            <thead><tr>
              <th v-for="key in tables ? columns : columns.slice(0, 1)" :key="key" scope="col"
                :aria-sort="key !== sortKey ? 'none' : ascending ? 'ascending' : 'descending'">
                <button type="button" class="table-sort" @click="sort(key)">
                  {{ headings[key] }} <AppIcon v-if="sortKey === key" :name="ascending ? 'ArrowUp' : 'ArrowDown'" :size="13" />
                </button>
              </th>
              <th v-if="!tables" scope="col">类型</th>
            </tr></thead>
            <tbody>
              <tr v-if="topGap" aria-hidden="true"><td :style="{ height: topGap + 'px' }" :colspan="tables ? columns.length : 2"></td></tr>
              <tr v-for="(child, index) in shown" :key="child.id" :aria-rowindex="start + index + 2"
                :class="{ selected: selection.includes(child.id) || (!selected && tables && inspector && inspected?.id === child.id) }"
                :aria-selected="selection.includes(child.id)" :draggable="store.draggableTable(child)"
                @dragstart="drag($event, child)" @dragend="store.draggedTables = []"
                @click="choose(child, $event)" @dblclick="emit('activate', child)" @contextmenu.prevent="selection = [child.id]; selected = child.id; emit('context', child, $event.clientX, $event.clientY)">
                <td><button class="table-name" type="button" @click="pick(child)" @keydown.enter.stop.prevent="emit('activate', child)"
                  @keydown.shift.f10="objectMenu($event, child)" @keydown.contextmenu="objectMenu($event, child)">
                  <AppIcon :name="child.kind ? objectIcons[child.kind] : 'Folder'" :size="15" />{{ child.label }}
                </button></td>
                <template v-if="tables">
                  <td :title="child.info?.comment || undefined">{{ child.info?.comment || '—' }}</td>
                  <td>{{ child.info?.rows != null ? BigInt(child.info.rows).toLocaleString('zh-CN') : '—' }}</td>
                  <td>{{ size(child.info?.bytes) }}</td>
                  <td v-if="profile?.engine !== 'postgres'">{{ child.info?.created || '—' }}</td>
                </template>
                <td v-else>{{ child.level === 'database' ? '数据库' : child.level === 'schema' ? '架构' : child.kind ? kinds[child.kind] : '' }}</td>
              </tr>
              <tr v-if="endGap" aria-hidden="true"><td :style="{ height: endGap + 'px' }" :colspan="tables ? columns.length : 2"></td></tr>
            </tbody>
          </table>
          <p v-if="!children.length" class="empty-rows">{{ search ? '没有匹配的对象' : '此分类暂无对象' }}</p>
        </div>
        <template v-if="tables && inspector && inspected">
          <div class="splitter inspector-grip" role="separator" aria-label="调整表信息宽度" aria-orientation="vertical"
            tabindex="0" :aria-valuenow="width" :aria-valuemin="236" :aria-valuemax="460"
            @pointerdown="($event.currentTarget as HTMLElement).setPointerCapture($event.pointerId)"
            @pointermove="resizePanel" @keydown.left.prevent="setWidth(width + 12)" @keydown.right.prevent="setWidth(width - 12)" />
          <ObjectInspector :node="inspected" :style="{ '--info-width': width + 'px' }"
            :size="size(inspected.info?.bytes)" @close="inspector = false" @structure="emit('structure', inspected!)" />
        </template>
        </div>
      </template>
    </template>
  </main>
</template>
