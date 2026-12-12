<script setup lang="ts">
import { computed, nextTick, onScopeDispose, ref, watch } from 'vue'
import { desktop } from '../desktop'
import { errorLabel, failure, type Failure, type GridFilter, type GridOptions, type Relation, type RowEdit, type TablePage } from '../model'
import AppIcon from './AppIcon.vue'
import AppDialog from './AppDialog.vue'
import DataGrid from './DataGrid.vue'
import { parseGrid, gridText } from '../grid-text'
import { type MenuItem } from './ActionMenu.vue'
import { useGridDrafts } from '../grid-drafts'
import FieldInput from './FieldInput.vue'
import { validateJson } from '../field-input'
import RowEditor from './RowEditor.vue'

const props = withDefaults(defineProps<{ profileId: string; table: Relation; refreshKey: number; active?: boolean; gridOptions?: GridOptions }>(), { active: true })
const emit = defineEmits<{ structure: []; pending: [changed: boolean, saving: boolean, batch: boolean] }>()
const result = ref<TablePage>()
const page = ref(1)
const size = ref(1000)
const busy = ref(false)
const error = ref<Failure>()
const selected = ref<number>()
const confirming = ref(false)
const deleting = ref(false)
const deleteError = ref<Failure>()
const rowEditor = ref<{ row?: number }>()
const options = ref<GridOptions>(props.gridOptions ?? {})
const filterDraft = ref<GridFilter[]>()
const contextColumn = ref<number>()
const filters = computed(() => options.value.filters ?? (options.value.filter ? [options.value.filter] : []))
const sorts = computed(() => options.value.sorts ?? (options.value.sort ? [options.value.sort] : []))
const exporting = ref('')
const notice = ref('')
const actionError = ref<Failure>()
const grid = ref<InstanceType<typeof DataGrid>>()
const preview = ref<{ edits: RowEdit[]; rows: (string | null)[][] }>()
const review = ref(false)
const changes = computed(() => review.value ? edits().flatMap(edit =>
  edit.values.map(v => [JSON.stringify(edit.key),v.column,v.previous ?? null,v.value])) : [])
const pasteError = ref('')
const landing = ref({ page: 1, size: 1000 })
let request = 0

const offset = computed(() => (page.value - 1) * size.value)
const selectedKey = computed(() => selected.value === undefined ? undefined : result.value?.rowKeys?.[selected.value])
const selectedRow = computed(() => selected.value === undefined ? undefined : result.value?.rows[selected.value])
const { manual, draft, staged, count, changePage, dirty, canUndo, canRedo, history, stage, stageRows, clear, edits } = useGridDrafts(result)
const saving = ref(false)
const discarding = ref(false)
const pageLocked = computed(() => busy.value || saving.value || (manual.value ? !result.value?.stableOrder : !!draft.value))
const locked = computed(() => busy.value || saving.value || !!draft.value || manual.value)
const ready = computed(() => !locked.value && !!result.value && !error.value)
const pending = computed(() => dirty.value || !!preview.value || !!rowEditor.value)
watch([pending, saving, manual], ([changed, writing, batch]) => emit('pending', changed, writing, batch), { flush: 'sync' })
watch(() => props.active, async active => {
  if (active && (pending.value || manual.value)) {
    await nextTick()
    if (props.active) grid.value?.box?.focus({ preventScroll: true })
  }
})
const visibleRows = computed(() => {
  if (!staged.size) return result.value!
  const data = result.value!
  return { columns: data.columns, rows: data.rows.map((row, index) => staged.get(index) ?? row) }
})
const editable = computed(() => ready.value && !!selectedKey.value && result.value?.columns.some((column, index) =>
  result.value?.editableColumns?.includes(column) && !result.value?.truncated?.[selected.value!]?.includes(index)
))
const operators = { contains: '包含', equals: '等于', notEquals: '排除', isNull: '为 NULL', isNotNull: '不为 NULL' }
function description(rules: GridFilter[]) {
  return rules.reduce((summary, rule, index) => {
    const label = rule.column + ' ' + operators[rule.operator]
    const text = ['isNull', 'isNotNull'].includes(rule.operator) ? label : label + ' ' + (rule.value || '空字符串')
    return index ? '(' + summary + (rule.or ? ' 或 ' : ' 且 ') + text + ')' : text
  }, '')
}
const filterSummary = computed(() => description(filters.value))

const insertRows = computed(() => {
  const range = grid.value?.range
  if (!range) return selected.value === undefined ? [] : [selected.value]
  return Array.from({ length: range.last - range.first + 1 }, (_, i) => range.first + i)
})

const items = computed<MenuItem[]>(() => {
  if (!result.value || selected.value === undefined || !ready.value) return []
  const data = result.value
  const index = selected.value
  const columns = data.sqlColumns ?? []
  const complete = (i: number) => !data.truncated?.[index]?.includes(i)
  const keyed = !!selectedKey.value && columns.some(c => c.primary)
  const canWrite = (update: boolean) => {
    const indexes = columns.flatMap((c, i) => c.writable && !(update && c.primary) ? [i] : [])
    const rows = update ? [index] : insertRows.value
    return indexes.length > 0 && rows.every(row => indexes.every(i => !data.truncated?.[row]?.includes(i)))
  }
  const col = contextColumn.value
  const quick: MenuItem[] = []
  if (col !== undefined) {
    const cell = data.rows[index][col]
    const disabled = !complete(col) || (cell?.length ?? 0) > 1024 || filters.value.length >= 32
    for (const exclude of [false, true]) {
      const operator = cell === null ? (exclude ? 'isNotNull' : 'isNull') : (exclude ? 'notEquals' : 'equals')
      quick.push({ label: exclude ? '排除当前值' : '筛选当前值', icon: 'Filter', disabled,
        action: () => filter([...filters.value, { column: data.columns[col], operator, value: cell ?? '' }]) })
    }
  }
  return [
    ...quick,
    { label: '复制选中行', icon: 'Copy', action: () => copyRow() },
    { label: '复制为 INSERT 语句', icon: 'Plus', disabled: !canWrite(false), action: () => copyRow('INSERT') },
    { label: '复制为 UPDATE 语句', icon: 'Pencil', disabled: !keyed || !canWrite(true), action: () => copyRow('UPDATE') },
    { label: '复制为 SELECT 语句', icon: 'Search', disabled: !keyed, action: () => copyRow('SELECT') },
    { label: '编辑选中行', divider: true, icon: 'Pencil', disabled: !editable.value, action: () => editRow() },
    { label: '删除选中行', icon: 'Trash2', danger: true, disabled: !selectedKey.value, action: confirmDelete },
  ]
})

function writable(row: number, column: number) {
  const data = result.value
  return data?.rowKeys?.[row] && !(manual.value && data.keyColumns?.includes(data.columns[column])) && data.editableColumns?.includes(data.columns[column]) &&
    !data.truncated?.[row]?.includes(column)
}

async function beginEdit(row: number, column: number) {
  if (!result.value || saving.value || busy.value || error.value || (!manual.value && draft.value)) return
  if (manual.value && draft.value?.row !== row) stage()
  selected.value = row
  if (!writable(row, column)) {
    notice.value = selectedKey.value ? '该字段只读或内容已截断' : '缺少可用于编辑的完整主键'
    return
  }
  notice.value = ''
  actionError.value = undefined
  if (draft.value?.row !== row) draft.value = { row, column, cells: [...(staged.get(row) ?? result.value.rows[row])] }
  else draft.value.column = column
  await nextTick()
  const input = grid.value?.box?.querySelector<HTMLElement>('[data-column="' + column + '"]')
  input?.focus()
  if (input instanceof HTMLTextAreaElement) input.select()
}

function cancelEdit() {
  if (saving.value) return
  draft.value = undefined
  actionError.value = undefined
  notice.value = ''
}

function leaveManual() {
  if (saving.value) return
  if (dirty.value) {
    discarding.value = true
    return
  }
  clear()
  manual.value = false
}

function discardAll() {
  clear()
  discarding.value = manual.value = false
  actionError.value = undefined
}

function undo(event: KeyboardEvent) {
  if (!manual.value || saving.value || event.isComposing || !event.ctrlKey) return
  const key = event.key.toLowerCase()
  if (key !== 'z' && key !== 'y') return
  event.preventDefault()
  history(key === 'y' || event.shiftKey)
  grid.value?.box?.focus()
}

function tabShortcut(event: KeyboardEvent) {
  if (!props.active || !event.ctrlKey || event.defaultPrevented || document.querySelector('dialog[open]')) return
  if (!(event.target instanceof HTMLElement && event.target.closest('[role="tablist"]'))) return
  if (event.key.toLowerCase() === 's' && dirty.value) {
    event.preventDefault()
    void saveEdit()
  } else undo(event)
}

function finishRow() {
  if (!manual.value) return void saveEdit()
  stage()
  grid.value?.box?.focus()
}

async function saveEdit() {
  if (!result.value || saving.value || busy.value || (!draft.value && !manual.value)) return
  actionError.value = undefined
  try {
    const updates = edits()
    if (!updates.length) return cancelEdit()
    for (const update of updates) {
      for (const change of update.values) {
        validateJson(result.value.fieldTypes?.[result.value.columns.indexOf(change.column)], change.value, change.column)
      }
    }
    saving.value = true
    if (manual.value) await desktop.saveRows(props.profileId, props.table, updates)
    else await desktop.saveRow(props.profileId, props.table, updates[0])
    clear()
    manual.value = false
    notice.value = '已保存 ' + updates.length + ' 行'
    await load(page.value, size.value, true)
  } catch (cause) {
    actionError.value = failure(cause)
  } finally {
    saving.value = false
  }
}

async function load(targetPage: number, targetSize = size.value, preserveScroll = false) {
  if (targetPage < 1 || preview.value || (manual.value ? pageLocked.value || targetPage === page.value : draft.value)) return
  if (manual.value) stage()
  const token = ++request
  landing.value = { page: targetPage, size: targetSize }
  busy.value = true
  error.value = undefined
  selected.value = undefined
  try {
    const settings = options.value
    const data = await (filters.value.length || sorts.value.length
      ? desktop.tablePage(props.profileId, props.table, targetPage, targetSize, settings)
      : desktop.tablePage(props.profileId, props.table, targetPage, targetSize))
    if (token !== request) return
    if (manual.value) changePage(data)
    if (!preserveScroll) grid.value?.resetScroll()
    result.value = data
    page.value = targetPage
    size.value = targetSize
  } catch (cause) {
    if (token === request) {
      if (manual.value) actionError.value = failure(cause)
      else error.value = failure(cause)
    }
  } finally {
    if (token === request) busy.value = false
  }
}

async function removeRow() {
  const key = selectedKey.value
  if (!key || deleting.value) return
  deleting.value = true
  deleteError.value = undefined
  try {
    await desktop.deleteRow(props.profileId, props.table, result.value?.keyColumns ?? [], key)
    confirming.value = false
    const previous = (result.value?.rows.length ?? 0) === 1 && page.value > 1
    await load(previous ? page.value - 1 : page.value)
  } catch (cause) {
    deleteError.value = failure(cause)
  } finally {
    deleting.value = false
  }
}

function confirmDelete() {
  deleteError.value = undefined
  confirming.value = true
}

function newRule(): GridFilter {
  return { column: result.value!.columns[0], operator: 'contains', value: '' }
}
function openFilter() {
  filterDraft.value = filters.value.length ? filters.value.map(rule => ({ ...rule })) : [newRule()]
}

function filter(rules: GridFilter[] = []) {
  delete options.value.filter
  delete options.value.filters
  if (rules.length) delete rules[0].or
  if (rules.length === 1) options.value.filter = rules[0]
  else if (rules.length) options.value.filters = rules
  filterDraft.value = undefined
  void load(1)
}

function sort(column?: string, append = false) {
  const list = append ? [...sorts.value] : []
  const index = list.findIndex(item => item.column === column)
  const current = append ? list[index] : sorts.value.length === 1 ? sorts.value[0] : undefined
  if (column && current?.column !== column) {
    if (list.length >= 32) { notice.value = '最多支持 32 个排序字段'; return }
    list.push({ column, descending: false })
  } else if (current && !current.descending) list[append ? index : 0] = { ...current, descending: true }
  else if (index >= 0) list.splice(index, 1)
  delete options.value.sort
  delete options.value.sorts
  if (list.length === 1) options.value.sort = list[0]
  else if (list.length) options.value.sorts = list
  void load(1)
}

function editRow(index = selected.value) {
  if (index === undefined || !ready.value) return
  selected.value = index
  if (editable.value) rowEditor.value = { row: index }
}

function rowSaved() {
  notice.value = rowEditor.value?.row === undefined ? '已新增记录' : '已保存记录'
  rowEditor.value = undefined
  void load(page.value)
}

async function copyRow(kind?: 'INSERT' | 'UPDATE' | 'SELECT') {
  if (!selectedRow.value || !result.value || selected.value === undefined) return
  notice.value = ''
  actionError.value = undefined
  try {
    if (kind === 'INSERT') {
      const statements: string[] = []
      const data = result.value
      const table = props.table
      for (const row of insertRows.value) {
        statements.push(await desktop.rowSql(table, data, row, kind))
      }
      await navigator.clipboard.writeText(statements.join('\n'))
      notice.value = `已复制 ${statements.length} 条 INSERT 语句`
      return
    }
    const text = kind ? await desktop.rowSql(props.table, result.value, selected.value, kind)
      : gridText([selectedRow.value])
    await navigator.clipboard.writeText(text)
    notice.value = kind ? '已复制 ' + kind + ' 语句' : '已复制记录'
  } catch (cause) {
    actionError.value = failure(cause)
  }
}

async function exportCsv() {
  if (exporting.value) return
  const id = crypto.randomUUID()
  exporting.value = id
  notice.value = ''
  actionError.value = undefined
  try {
    const result = await desktop.exportTableCsv(props.profileId, id, props.table, options.value)
    if (result) notice.value = `已导出 ${result.rows} 行`
  } catch (cause) {
    const error = failure(cause)
    if (error.kind !== 'cancelled') actionError.value = error
  } finally {
    exporting.value = ''
  }
}

function preparePaste(row: number, col: number, text: string, columns:number[]) {
  const data = result.value
  if (!data || busy.value || saving.value || draft.value || error.value) return
  notice.value = pasteError.value = ''
  actionError.value = undefined
  try {
    const batch = new Map<number,(string|null)[]>()
    const cells = parseGrid(text)
    if (row + cells.length > data.rows.length || cells[0].length > columns.length || columns[0] !== col) {
      throw new Error('粘贴范围超出当前页的已有行或字段')
    }
    const edits: RowEdit[] = []
    const rows: (string | null)[][] = []
    cells.forEach((values, i) => {
      const r = row + i
      const number = String(offset.value + r + 1)
      const key = data.rowKeys?.[r]
      if (!key?.length) throw new Error('第 ' + number + ' 行缺少完整主键')
      const changes = values.flatMap((value, j) => {
        const c = columns[j]
        const column = data.columns[c]
        if (!writable(r, c) || data.keyColumns?.includes(column)) {
          throw new Error('第 ' + number + ' 行的 ' + column + ' 是主键、只读或已截断，无法粘贴')
        }
        validateJson(data.fieldTypes?.[c], value, column)
        const previous = (staged.get(r) ?? data.rows[r])[c]
        if (previous === value) return []
        if (manual.value) {
          if (!batch.has(r)) batch.set(r,[...(staged.get(r) ?? data.rows[r])])
          batch.get(r)![c] = value
        }
        rows.push([number, column, previous, value])
        return [{ column, value, previous }]
      })
      if (changes.length) edits.push({ mode: 'update', keyColumns: data.keyColumns ?? [], key, values: changes })
    })
    if (batch.size) stageRows(batch)
    else if (edits.length) preview.value = { edits, rows }
    else notice.value = '没有数据变化'
  } catch (cause) {
    actionError.value = failure(cause)
  }
}

async function commitPaste() {
  if (!preview.value || saving.value) return
  const { edits } = preview.value
  saving.value = true
  pasteError.value = ''
  try {
    await desktop.saveRows(props.profileId, props.table, edits)
    preview.value = undefined
    notice.value = '已更新 ' + edits.length + ' 行'
    await load(page.value, size.value, true)
  } catch (cause) {
    pasteError.value = failure(cause).message
  } finally {
    saving.value = false
  }
}

function cancelExport() {
  if (exporting.value) void desktop.cancel(exporting.value).catch(cause => { actionError.value = failure(cause) })
}

watch(() => props.refreshKey, () => {
  if (props.active !== false) void load(page.value)
}, { immediate: true })
window.addEventListener('keydown', tabShortcut)
onScopeDispose(() => {
  window.removeEventListener('keydown', tabShortcut)
  request++
})
</script>

<template>
  <div class="table-data" @keydown="undo" @keydown.ctrl.s.prevent.stop="saveEdit" @keydown.esc="draft && cancelEdit()">
    <div class="object-actions table-page-tools">
      <template v-if="manual">
        <button type="button" class="button primary" :disabled="saving || busy || !dirty" @click="saveEdit">
          <AppIcon :name="saving ? 'LoaderCircle' : 'Save'" />{{ saving ? '正在提交' : '提交修改' }}
        </button>
        <button class="icon-button" title="查看待提交修改" aria-label="查看待提交修改" :disabled="saving || busy || !dirty" @click="review = true"><AppIcon name="Eye" /></button>
        <button class="icon-button" title="撤销 (Ctrl+Z)" aria-label="撤销" :disabled="saving || !canUndo" @click="history(false)"><AppIcon name="Undo2" /></button>
        <button class="icon-button" title="重做 (Ctrl+Y)" aria-label="重做" :disabled="saving || !canRedo" @click="history(true)"><AppIcon name="Redo2" /></button>
        <button v-if="draft" class="button" title="将当前字段设为 NULL" :disabled="saving" @click="draft.cells[draft.column] = null">NULL</button>
        <button class="button" :disabled="saving || busy" @click="leaveManual">{{ dirty ? '放弃修改' : '退出批量编辑' }}</button>
        <span class="muted">{{ count ? count + ' 行已暂存' : '批量编辑' }}</span>
      </template>
      <template v-else-if="draft">
        <button class="icon-button" title="保存 (Ctrl+S)" aria-label="保存行内修改" :disabled="saving" @click="saveEdit">
          <AppIcon :name="saving ? 'LoaderCircle' : 'Save'" :class="{ spinning: saving }" />
        </button>
        <button class="icon-button" title="取消 (Esc)" aria-label="取消行内修改" :disabled="saving" @click="cancelEdit"><AppIcon name="X" /></button>
        <button class="button" title="将当前字段设为 NULL" :disabled="saving" @click="draft.cells[draft.column] = null">NULL</button>
        <span class="muted">{{ saving ? '正在保存' : '第 ' + (offset + draft.row + 1) + ' 行 · ' + result?.columns[draft.column] }}</span>
      </template>
      <template v-else>
      <button class="icon-button" type="button" title="刷新数据 (F5)" aria-label="刷新表数据" :disabled="busy"
        @click="load(page)"><AppIcon name="RefreshCw" /></button>
      <button class="icon-button" type="button" title="查看表结构" aria-label="查看表结构"
        @click="emit('structure')"><AppIcon name="Columns3" /></button>
      <button class="icon-button" type="button" title="筛选整张表" aria-label="筛选整张表" :aria-pressed="!!filters.length"
        :disabled="busy || !result" @click="openFilter"><AppIcon name="Filter" /></button>
      <button class="button" type="button" :disabled="!ready || !result?.keyColumns?.length || !result.editableColumns?.length"
        @click="manual = true; notice = ''">批量编辑</button>
      <button class="icon-button" type="button" title="新增记录" aria-label="新增记录"
        :disabled="!ready || !result?.insertable" @click="rowEditor = {}"><AppIcon name="Plus" /></button>
      <button class="icon-button" type="button" aria-label="编辑选中行"
        :title="editable ? '编辑选中行' : '选中具有完整主键和可编辑字段的行'"
        :disabled="!editable" @click="editRow()"><AppIcon name="Pencil" /></button>
      <button class="icon-button" type="button" aria-label="删除选中行"
        :title="selectedKey ? '删除选中行' : '选中具有完整主键的行后可删除'"
        :disabled="!selectedKey || !ready || deleting" @click="confirmDelete"><AppIcon name="Trash2" /></button>
      <button class="icon-button" type="button" title="复制选中行预览" aria-label="复制选中行"
        :disabled="!selectedRow || !ready" @click="copyRow()"><AppIcon name="Copy" /></button>
      <button v-if="!exporting" class="icon-button" type="button" title="导出所有匹配行到 CSV" aria-label="导出表数据 CSV"
        :disabled="!ready" @click="exportCsv"><AppIcon name="Download" /></button>
      <button v-else class="icon-button" type="button" title="取消 CSV 导出" aria-label="取消 CSV 导出" @click="cancelExport"><AppIcon name="X" /></button>
      <button v-if="sorts.length" class="icon-button" title="清除排序" aria-label="清除排序" :disabled="busy" @click="sort()"><AppIcon name="ArrowDownAZ" /></button>
      <button v-if="filterSummary" type="button" class="button active-filter" :title="'清除筛选 · ' + filterSummary"
        :disabled="busy" @click="filter()"><span>{{ filterSummary }}</span><AppIcon name="X" :size="13" /></button>
      </template>
      <span v-if="busy" class="muted" role="status"><AppIcon name="LoaderCircle" class="spinning" :size="14" /> 正在读取数据</span>
      <span class="spacer"></span>
      <span v-if="exporting || notice" class="muted row-count" role="status">{{ exporting ? '正在导出 CSV' : notice }}</span>
      <span v-if="result && !result.stableOrder" class="muted row-count" title="未检测到主键，页间顺序可能变化">无主键</span>
      <span v-if="result?.shortened" class="muted row-count" title="长值仅预览，导出的 SQL 保留完整值">含截断预览</span>
    </div>

    <div v-if="actionError" class="inline-error" role="alert">
      <AppIcon name="CircleAlert" /><span>{{ errorLabel(actionError) }} · {{ actionError.message }}</span>
      <button class="icon-button" type="button" aria-label="关闭提示" @click="actionError = undefined"><AppIcon name="X" /></button>
    </div>
    <div v-if="error" class="inline-error" role="alert">
      <AppIcon name="CircleAlert" />
      <span><strong>{{ errorLabel(error) }}</strong> · {{ error.message }}</span>
      <button class="button" type="button" @click="load(landing.page, landing.size)">重试</button>
    </div>

    <DataGrid v-if="result" ref="grid" label="表数据" :data="visibleRows" :offset="offset" :locked="busy || saving || !!draft" :disable-sort="locked"
      :aria-busy="busy" editable :sorts="sorts" @context="contextColumn = $event" :actions="items" @sort="sort" @select="selected = $event"
      @edit="beginEdit" @edit-row="editRow" @paste="preparePaste">
      <template #cell="{ row, column, cell }">
        <template v-if="draft?.row === row && writable(row, column)">
          <span class="cell-measure" aria-hidden="true">{{ cell ?? 'NULL' }}</span>
          <FieldInput v-model="draft.cells[column]" :type="result!.fieldTypes?.[column]" :name="result!.columns[column]" :data-column="column"
            :aria-label="result!.columns[column]" :disabled="saving" :class="{ changed: draft.cells[column] !== cell }"
            :placeholder="draft.cells[column] === null ? 'NULL' : ''" @focus="draft.column = column"
            @contextmenu.stop @keydown.enter.exact="!$event.isComposing && ($event.preventDefault(), finishRow())" />
        </template>
        <span v-else-if="staged.has(row) && cell !== result!.rows[row][column]" class="pending-cell" :title="cell ?? 'NULL'">{{ cell ?? 'NULL' }}</span>
        <span v-else-if="cell === null" class="muted data-null">NULL</span>
        <span v-else :title="cell">{{ cell }}</span>
      </template>
      <p class="empty-rows">{{ filters.length ? '没有匹配的数据' : page === 1 ? '表中暂无数据' : '本页没有数据' }}</p>
    </DataGrid>
    <div v-else class="object-scroll" aria-busy="true"></div>

    <footer class="object-actions data-pager" aria-label="表数据分页">
      <span v-if="result" class="muted row-count">
        {{ result.rows.length ? `第 ${offset + 1}–${offset + result.rows.length} 行` : '0 行' }}
      </span>
      <span class="spacer"></span>
      <label class="page-size">每页
        <select :value="size" :disabled="locked" aria-label="每页行数"
          @change="load(1, Number(($event.target as HTMLSelectElement).value))">
          <option :value="100">100</option>
          <option :value="500">500</option>
          <option :value="1000">1000</option>
        </select>
      </label>
      <button class="icon-button" type="button" aria-label="上一页" title="上一页" :disabled="pageLocked || page <= 1"
        @click="load(page - 1)"><AppIcon name="ArrowLeft" /></button>
      <span class="page-number" aria-live="polite">第 {{ page }} 页</span>
      <button class="icon-button" type="button" aria-label="下一页" title="下一页" :disabled="pageLocked || !result?.hasNext"
        @click="load(page + 1)"><AppIcon name="ArrowRight" /></button>
    </footer>
    <AppDialog v-if="discarding" title="放弃修改" compact @dismiss="discarding = false">
      <div class="prompt-body">
        <p>放弃当前表所有未提交的修改？</p>
        <footer class="dialog-actions"><span class="spacer"></span>
          <button class="button" autofocus @click="discarding = false">继续编辑</button>
          <button class="button danger" @click="discardAll">放弃修改</button>
        </footer>
      </div>
    </AppDialog>
    <AppDialog v-if="filterDraft && result" title="筛选表数据" wide @dismiss="filterDraft = undefined">
      <form class="prompt-body filter-form" @submit.prevent="filter(filterDraft)">
        <div v-for="(rule, index) in filterDraft" :key="index" class="rule form-grid">
          <select v-if="index" v-model="rule.or" aria-label="组合方式">
            <option :value="false">且</option><option :value="true">或</option>
          </select>
          <span v-else class="muted">条件</span>
          <select v-model="rule.column" aria-label="字段"><option v-for="column in result.columns" :key="column">{{ column }}</option></select>
          <select v-model="rule.operator" aria-label="条件"><option v-for="(name, key) in operators" :key="key" :value="key">{{ name }}</option></select>
          <input v-model="rule.value" aria-label="筛选值" :disabled="['isNull', 'isNotNull'].includes(rule.operator)"
            :required="rule.operator === 'contains'" maxlength="1024" />
          <button class="icon-button" type="button" title="移除条件" aria-label="移除条件" :disabled="filterDraft.length === 1"
            @click="filterDraft.splice(index, 1)"><AppIcon name="X" /></button>
        </div>
        <p v-if="filterDraft.length > 1" class="muted">{{ description(filterDraft) }}</p>
        <footer class="dialog-actions">
          <button class="button" type="button" :disabled="filterDraft.length >= 32" @click="filterDraft.push({ ...newRule(), or: false })"><AppIcon name="Plus" />添加条件</button>
          <span class="spacer"></span>
          <button class="button" type="button" @click="filterDraft = undefined">取消</button>
          <button class="button primary" type="submit">应用筛选</button>
        </footer>
      </form>
    </AppDialog>
    <AppDialog v-if="review" title="待提交修改" wide @dismiss="review=false">
      <div class="prompt-body paste-preview" @keydown.stop>
        <p>{{ table.name }} · {{ changes.length }} 处修改</p>
        <DataGrid label="修改清单" :data="{ columns:['主键值','字段','原值','新值'],rows:changes }" />
        <footer class="dialog-actions"><span class="spacer"></span><button class="button" @click="review=false">返回编辑</button></footer>
      </div>
    </AppDialog>
    <AppDialog v-if="preview" title="确认粘贴" wide :busy="saving" @dismiss="!saving && (preview = undefined)">
      <div class="prompt-body paste-preview">
        <p>{{ [table.database, table.schema, table.name].filter(Boolean).join('.') }} · {{ preview.edits.length }} 行，{{ preview.rows.length }} 处修改。空白单元格写入空字符串。</p>
        <DataGrid label="待提交的修改" :data="{ columns: ['目标行号', '字段', '原值', '新值'], rows: preview.rows }" />
        <p v-if="pasteError" role="alert" class="error-text">{{ pasteError }}</p>
        <footer class="dialog-actions">
          <span class="spacer"></span>
          <button type="button" class="button" autofocus :disabled="saving" @click="preview = undefined">取消</button>
          <button type="button" class="button primary" :disabled="saving" @click="commitPaste">{{ saving ? '正在提交' : '提交修改' }}</button>
        </footer>
      </div>
    </AppDialog>
    <RowEditor v-if="rowEditor && result" :profile-id="profileId" :table="table" :data="result" :row="rowEditor.row"
      @close="rowEditor = undefined" @saved="rowSaved" @saving="saving = $event" />
    <AppDialog v-if="confirming" title="删除选中行" compact :busy="deleting"
      @dismiss="!deleting && (confirming = false)">
      <div class="prompt-body">
        <p>删除「{{ table.name }}」第 {{ offset + (selected ?? 0) + 1 }} 行？此操作不可撤销，数据库的级联删除规则仍会生效。</p>
        <p v-if="deleteError" class="error-text" role="alert">{{ errorLabel(deleteError) }} · {{ deleteError.message }}</p>
        <footer class="dialog-actions">
          <span class="spacer"></span>
          <button type="button" class="button" autofocus :disabled="deleting" @click="confirming = false">取消</button>
          <button type="button" class="button danger" :disabled="deleting" @click="removeRow">{{ deleting ? '正在删除' : '删除' }}</button>
        </footer>
      </div>
    </AppDialog>
  </div>
</template>

<style scoped>
.pending-cell { margin: 0 -12px; padding: 0 12px; line-height: 29px; background: var(--accent-soft); box-shadow: inset 3px 0 var(--accent); }
.filter-form { max-height: 70vh; overflow: auto; }
.rule { display: grid; grid-template-columns: 65px minmax(0, 1fr) 112px minmax(0, 1.5fr) 32px; gap: 8px; align-items: center; margin-bottom: 8px; }
.rule :is(select, input) { min-width: 0; width: 100%; }
.paste-preview { display: flex; flex-direction: column; height: min(60vh, 480px); }
.paste-preview p { overflow-wrap: anywhere; }
.paste-preview :deep(.data-table) { min-width: 100%; }
.cell-measure { visibility: hidden; }
.data-table .field-value { position: absolute; inset: 0; }
.data-table .field-value > :deep(:is(textarea, select, input)) {
  width: 100%;
  height: 100%;
  min-height: 0;
  padding: 4px 12px;
  resize: none;
  border: 1px solid var(--line-deep);
  border-radius: 0;
  background: var(--panel);
  color: var(--text);
  font: inherit;
  white-space: pre;
  scrollbar-width: none;
}
.data-table :deep(.changed) { background: var(--accent-soft); }
.data-table .field-value > :deep(:focus) { outline: 2px solid var(--accent); outline-offset: -2px; }
</style>
