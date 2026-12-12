<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { engineList, errorLabel, objectIcons, type CatalogNode, type Engine, type TreeRow } from '../model'
import { useWorkspace } from '../workspace'
import AppIcon from './AppIcon.vue'
import EngineLogo from './EngineLogo.vue'

const emit = defineEmits<{
  create: [event: MouseEvent]
  activate: [node: CatalogNode]
  context: [node: CatalogNode, x: number, y: number]
  failure: [error: unknown]
  copyTables: [tables: CatalogNode[], target: CatalogNode]
}>()
const store = useWorkspace()
const search = ref<HTMLInputElement>()
const treeElement = ref<HTMLElement>()
const groupDrag = ref<string>()
const dragging = ref('')
const dropTarget = ref('')
const tabStop = computed(() => store.currentNode?.id || store.tree[0]?.node.id)
const stateNames = { offline: '未连接', online: '已连接', connecting: '正在连接', failed: '连接失败' }

defineExpose({ focusSearch: () => search.value?.focus() })

function icon(row: TreeRow) {
  const { node, open } = row
  if (node.level === 'group' || node.level === 'category') return open ? 'FolderOpen' : 'Folder'
  if (node.level === 'schema') return 'Layers'
  return objectIcons[node.kind || 'table']
}

function engine(node: CatalogNode): Engine {
  const type = store.profileIndex.get(node.profileId || '')?.engine
  return type && engineList.includes(type) ? type : 'mysql'
}

function click(event: MouseEvent, row: TreeRow) {
  store.select(row.node, event)
  if (row.node.level === 'category' && !event.ctrlKey && !event.metaKey && !event.shiftKey) {
    store.openTab(row.node)
  }
}

function toggle(row: TreeRow) {
  if (row.node.level === 'connection' && store.states[row.node.profileId || ''] !== 'online') {
    store.select(row.node)
    emit('activate', row.node)
  } else {
    void store.setExpanded(row.node, !store.isExpanded(row.node))
  }
}

function menu(event: MouseEvent, node: CatalogNode) {
  if (!store.selected.includes(node.id)) store.select(node)
  emit('context', node, event.clientX, event.clientY)
}

async function focusRow(node: CatalogNode, event?: KeyboardEvent) {
  store.select(node, event)
  await nextTick()
  const children = treeElement.value?.querySelectorAll<HTMLElement>('[role="treeitem"]')
  Array.from(children || []).find(child => child.dataset.node === node.id)?.focus()
}

function key(event: KeyboardEvent, row: TreeRow) {
  const { node } = row
  if (event.key === 'Enter') {
    event.preventDefault()
    emit('activate', node)
    return
  }
  if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
    event.preventDefault()
    const bounds = (event.currentTarget as HTMLElement).getBoundingClientRect()
    emit('context', node, bounds.left + 25, bounds.bottom)
    return
  }
  if (event.key === ' ' && event.ctrlKey) {
    event.preventDefault()
    store.select(node, event)
    return
  }
  const position = store.tree.findIndex(row => row.node.id === node.id)
  const firstChild = store.tree[position + 1]?.node
  let target: CatalogNode | undefined
  switch (event.key) {
    case 'Home': target = store.tree[0]?.node; break
    case 'End': target = store.tree.at(-1)?.node; break
    case 'ArrowDown': target = firstChild; break
    case 'ArrowUp': target = store.tree[position - 1]?.node; break
    case 'ArrowRight':
      if (node.level !== 'object' && !row.open) toggle(row)
      else if (firstChild?.parentId === node.id) target = firstChild
      break
    case 'ArrowLeft':
      if (node.level !== 'object' && row.open) toggle(row)
      else target = node.parentId ? store.findNode(node.parentId) : undefined
      break
    default: return
  }
  event.preventDefault()
  if (target) void focusRow(target, event)
}

function drag(event: DragEvent, node: CatalogNode) {
  if (store.draggableTable(node)) {
    const ids = new Set(store.selected)
    const selection = store.tree.map(row => row.node).filter(item => ids.has(item.id))
    store.dragTables(event, node, selection)
    return
  }
  if (node.level==='group' && event.dataTransfer) {
    groupDrag.value = node.group ?? ''
    dragging.value = node.id
    event.dataTransfer.setData('application/x-datapilot-group',node.id)
    return
  }
  if (node.level !== 'connection' || !node.profileId || !event.dataTransfer) return
  dragging.value = node.profileId
  event.dataTransfer.effectAllowed = 'move'
  event.dataTransfer.setData('application/x-datapilot-connection', node.profileId)
}

function dragOver(event: DragEvent, node: CatalogNode) {
  if (store.draggedTables.length) {
    if (!store.canDropTables(node)) return
    event.preventDefault()
    if (event.dataTransfer) event.dataTransfer.dropEffect = 'copy'
    dropTarget.value = node.id
    return
  }
  if (groupDrag.value!==undefined && node.level!=='group') return
  if (!dragging.value || dragging.value === node.profileId || !['connection', 'group'].includes(node.level)) return
  event.preventDefault()
  if (event.dataTransfer) event.dataTransfer.dropEffect = 'move'
  dropTarget.value = node.id
}

function endDrag() {
  store.draggedTables = []
  groupDrag.value = undefined
  dragging.value = ''
  dropTarget.value = ''
}

async function drop(event: DragEvent, node: CatalogNode) {
  if (store.draggedTables.length) {
    event.preventDefault()
    if (store.canDropTables(node)) emit('copyTables', store.draggedTables, node)
    endDrag()
    return
  }
  if (!dragging.value) return
  event.preventDefault()
  const id = dragging.value, group = groupDrag.value
  endDrag()
  try {
    if (group!==undefined) {
      if (node.level==='group') await store.moveGroup(group,node.group ?? '')
    } else await store.moveProfile(id,node)
  } catch (error) { emit('failure', error) }
}
</script>

<template>
  <aside class="explorer" aria-label="资源管理器">
    <div class="explorer-heading">
      <AppIcon name="ListTree" />
      <h2>资源管理器</h2>
      <button type="button" class="icon-button" title="新建连接" aria-label="新建连接" data-menu-trigger
        @click="emit('create', $event)"><AppIcon name="Plus" /></button>
    </div>
    <label class="tree-search">
      <AppIcon name="Search" />
      <input ref="search" v-model="store.filter" type="search" placeholder="搜索对象" title="搜索连接、主机、用户、数据库、已加载对象及表备注 (Ctrl+Shift+F)" aria-label="筛选资源" />
      <kbd v-if="!store.filter">Ctrl ⇧ F</kbd>
    </label>
    <div v-if="store.started && !store.tree.length" class="explorer-empty">
      <AppIcon :name="store.filter ? 'Search' : 'Cable'" :size="22" />
      <p>{{ store.filter ? '没有匹配的资源' : '暂无连接' }}</p>
    </div>
    <div v-else ref="treeElement" class="tree" role="tree" aria-label="数据库对象" aria-multiselectable="true">
      <div v-for="row in store.tree" :key="row.node.id" class="tree-item-wrap">
        <div class="tree-row" role="treeitem" :data-node="row.node.id" :aria-level="row.depth"
          :aria-selected="store.selected.includes(row.node.id)"
          :aria-expanded="row.node.level === 'object' ? undefined : row.open"
          :tabindex="tabStop === row.node.id ? 0 : -1"
          :class="[{ selected: store.selected.includes(row.node.id), 'drop-target': dropTarget === row.node.id }, row.node.level]"
          :style="{ '--depth': row.depth - 1 }"
          :draggable="store.draggableTable(row.node) || ['connection','group'].includes(row.node.level)"
          @keydown="key($event, row)" @click="click($event, row)" @dblclick="emit('activate', row.node)"
          @contextmenu.prevent="menu($event, row.node)" @dragstart="drag($event, row.node)" @dragend="endDrag"
          @dragover="dragOver($event, row.node)" @dragleave="dropTarget = ''" @drop="drop($event, row.node)">
          <button v-if="row.node.level !== 'object'" class="tree-arrow" type="button" tabindex="-1"
            :aria-label="row.open ? '折叠' : '展开'" @click.stop="toggle(row)" @dblclick.stop>
            <AppIcon :name="row.open ? 'ChevronDown' : 'ChevronRight'" :size="14" />
          </button>
          <span v-else class="tree-arrow"></span>
          <EngineLogo v-if="row.node.level === 'connection' || row.node.level === 'database'" :engine="engine(row.node)"
            :size="row.node.level === 'connection' ? 'small' : 'compact'" labeled />
          <AppIcon v-else :name="icon(row)" :size="16" class="node-icon" />
          <span class="tree-label" :title="row.node.label">{{ row.node.label }}</span>
          <template v-if="row.node.level === 'connection'">
            <AppIcon v-if="store.states[row.node.profileId || ''] === 'connecting'" name="LoaderCircle" class="spinning" :size="13" />
            <span v-else class="state-dot" :class="store.states[row.node.profileId || ''] || 'offline'"
              :title="stateNames[store.states[row.node.profileId || ''] || 'offline']" aria-hidden="true"></span>
            <span class="visually-hidden">{{ stateNames[store.states[row.node.profileId || ''] || 'offline'] }}</span>
          </template>
          <AppIcon v-if="store.requests[row.node.id]" name="LoaderCircle" :size="13" class="spinning" />
          <AppIcon v-if="store.catalogErrors[row.node.id]" name="CircleAlert" :size="14" class="error-text" />
        </div>
        <button v-if="row.open && store.catalogErrors[row.node.id]" class="tree-retry" type="button"
          :style="{ '--depth': row.depth - 1 }"
          :title="store.catalogErrors[row.node.id].message" @click="store.load(row.node, true)">
          {{ errorLabel(store.catalogErrors[row.node.id]) }} · 重试
        </button>
      </div>
    </div>
    <footer class="explorer-footer"><AppIcon name="HardDrive" :size="14" />{{ store.portable ? '便携工作区' : '本地工作区' }}</footer>
  </aside>
</template>
