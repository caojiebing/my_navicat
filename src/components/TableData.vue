<script setup lang="ts">
import { computed, onScopeDispose, ref, watch } from 'vue'
import { desktop } from '../desktop'
import { errorLabel, failure, type Failure, type GridFilter, type GridOptions, type Relation, type TablePage } from '../model'
import AppIcon from './AppIcon.vue'
import AppDialog from './AppDialog.vue'
import RowEditor from './RowEditor.vue'

const props = defineProps<{ profileId: string; table: Relation; refreshKey: number; gridOptions?: GridOptions }>()
const emit = defineEmits<{ structure: [] }>()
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
const filterDraft = ref<GridFilter>()
const exporting = ref('')
const notice = ref('')
const actionError = ref<Failure>()
const grid = ref<HTMLElement>()
const scroll = ref(0)
const height = 31
const landing = ref({ page: 1, size: 1000 })
let request = 0

const start = computed(() => Math.max(0, Math.floor(scroll.value / height) - 8))
const shown = computed(() => result.value?.rows.slice(start.value, start.value + 100) ?? [])
const top = computed(() => start.value * height)
const bottom = computed(() => Math.max(0, (result.value?.rows.length ?? 0) - start.value - shown.value.length) * height)
const offset = computed(() => (page.value - 1) * size.value)
const selectedKey = computed(() => selected.value === undefined ? undefined : result.value?.rowKeys?.[selected.value])
const selectedRow = computed(() => selected.value === undefined ? undefined : result.value?.rows[selected.value])
const ready = computed(() => !!result.value && !busy.value && !error.value)
const editable = computed(() => ready.value && !!selectedKey.value && result.value?.columns.some((column, index) =>
  result.value?.editableColumns?.includes(column) && !result.value?.truncated?.[selected.value!]?.includes(index)
))
const operators = { contains: '包含', equals: '等于', isNull: '为 NULL', isNotNull: '不为 NULL' }
const filterSummary = computed(() => {
  const rule = options.value.filter
  if (!rule) return ''
  const label = rule.column + ' ' + operators[rule.operator]
  if (rule.operator === 'isNull' || rule.operator === 'isNotNull') return label
  return label + (rule.value ? ' ' + rule.value : ' 空字符串')
})

async function load(targetPage: number, targetSize = size.value) {
  if (targetPage < 1) return
  const token = ++request
  landing.value = { page: targetPage, size: targetSize }
  busy.value = true
  error.value = undefined
  selected.value = undefined
  try {
    const settings = options.value
    const data = await (settings.filter || settings.sort
      ? desktop.tablePage(props.profileId, props.table, targetPage, targetSize, settings)
      : desktop.tablePage(props.profileId, props.table, targetPage, targetSize))
    if (token !== request) return
    if (grid.value) grid.value.scrollTop = 0
    scroll.value = 0
    result.value = data
    page.value = targetPage
    size.value = targetSize
  } catch (cause) {
    if (token === request) error.value = failure(cause)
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

function openFilter() {
  if (!result.value) return
  filterDraft.value = { ...(options.value.filter ?? { column: result.value.columns[0], operator: 'contains', value: '' }) }
}

function filter(value?: GridFilter) {
  options.value.filter = value
  filterDraft.value = undefined
  void load(1)
}

function sort(column: string) {
  const current = options.value.sort
  options.value.sort = current?.column !== column
    ? { column, descending: false }
    : current.descending ? undefined : { column, descending: true }
  void load(1)
}

function sortOrder(column: string) {
  const choice = options.value.sort
  if (choice?.column === column) return choice.descending ? 'descending' : 'ascending'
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

async function copyRow() {
  if (!selectedRow.value) return
  actionError.value = undefined
  try {
    const text = selectedRow.value.map(cell => cell !== null && /["\t\r\n]/.test(cell)
      ? '"' + cell.replaceAll('"', '""') + '"' : cell ?? '').join('\t')
    await navigator.clipboard.writeText(text)
    notice.value = '已复制记录'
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

function cancelExport() {
  if (exporting.value) void desktop.cancel(exporting.value).catch(cause => { actionError.value = failure(cause) })
}

watch(() => props.refreshKey, () => { void load(page.value) }, { immediate: true })
onScopeDispose(() => { request++ })
</script>

<template>
  <div class="table-data">
    <div class="object-actions table-page-tools">
      <button class="icon-button" type="button" title="刷新数据 (F5)" aria-label="刷新表数据" :disabled="busy"
        @click="load(page)"><AppIcon name="RefreshCw" /></button>
      <button class="icon-button" type="button" title="查看表结构" aria-label="查看表结构"
        @click="emit('structure')"><AppIcon name="Columns3" /></button>
      <button class="icon-button" type="button" title="筛选整张表" aria-label="筛选整张表" :aria-pressed="!!options.filter"
        :disabled="busy || !result" @click="openFilter"><AppIcon name="Filter" /></button>
      <button class="icon-button" type="button" title="新增记录" aria-label="新增记录"
        :disabled="!ready || !result?.insertable" @click="rowEditor = {}"><AppIcon name="Plus" /></button>
      <button class="icon-button" type="button" aria-label="编辑选中行"
        :title="editable ? '编辑选中行' : '选中具有完整主键和可编辑字段的行'"
        :disabled="!editable" @click="editRow()"><AppIcon name="Pencil" /></button>
      <button class="icon-button" type="button" aria-label="删除选中行"
        :title="selectedKey ? '删除选中行' : '选中具有完整主键的行后可删除'"
        :disabled="!selectedKey || !ready || deleting" @click="confirmDelete"><AppIcon name="Trash2" /></button>
      <button class="icon-button" type="button" title="复制选中行预览" aria-label="复制选中行"
        :disabled="!selectedRow || !ready" @click="copyRow"><AppIcon name="Copy" /></button>
      <button v-if="!exporting" class="icon-button" type="button" title="导出所有匹配行到 CSV" aria-label="导出表数据 CSV"
        :disabled="!ready" @click="exportCsv"><AppIcon name="Download" /></button>
      <button v-else class="icon-button" type="button" title="取消 CSV 导出" aria-label="取消 CSV 导出" @click="cancelExport"><AppIcon name="X" /></button>
      <button v-if="filterSummary" type="button" class="button active-filter" :title="'清除筛选 · ' + filterSummary"
        :disabled="busy" @click="filter()"><span>{{ filterSummary }}</span><AppIcon name="X" :size="13" /></button>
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

    <div ref="grid" class="object-scroll data-scroll" :aria-busy="busy"
      @scroll.passive="scroll = ($event.currentTarget as HTMLElement).scrollTop">
      <table v-if="result" class="object-table data-table" aria-label="表数据">
        <thead><tr>
          <th scope="col" class="data-row-number">行号</th>
          <th v-for="column in result.columns" :key="column" scope="col" :title="column" :aria-sort="sortOrder(column)">
            <button class="table-sort grid-sort" type="button" :disabled="busy" :aria-label="'按 ' + column + ' 排序'" @click="sort(column)">
              <span>{{ column }}</span>
              <AppIcon v-if="sortOrder(column)" :name="sortOrder(column) === 'descending' ? 'ArrowDown' : 'ArrowUp'" :size="13" />
            </button>
          </th>
        </tr></thead>
        <tbody>
          <tr v-if="top" class="data-spacer" aria-hidden="true"><td :style="{ height: top + 'px' }" :colspan="result.columns.length + 1"></td></tr>
          <tr v-for="(row, index) in shown" :key="offset + start + index"
            :class="{ selected: selected === start + index }" @click="selected = start + index">
            <th scope="row" class="data-row-number">
              <button class="data-pick-row" type="button" :aria-pressed="selected === start + index"
                :aria-label="'选中第 ' + (offset + start + index + 1) + ' 行'"
                @click="selected = start + index" @dblclick="editRow(start + index)">{{ offset + start + index + 1 }}</button>
            </th>
            <td v-for="(cell, column) in row" :key="column">
              <span v-if="cell === null" class="muted data-null">NULL</span>
              <span v-else :title="cell">{{ cell }}</span>
            </td>
          </tr>
          <tr v-if="bottom" class="data-spacer" aria-hidden="true"><td :style="{ height: bottom + 'px' }" :colspan="result.columns.length + 1"></td></tr>
        </tbody>
      </table>
      <p v-if="result && !result.rows.length" class="empty-rows">{{ options.filter ? '没有匹配的数据' : page === 1 ? '表中暂无数据' : '本页没有数据' }}</p>
    </div>

    <footer class="object-actions data-pager" aria-label="表数据分页">
      <span v-if="result" class="muted row-count">
        {{ result.rows.length ? `第 ${offset + 1}–${offset + result.rows.length} 行` : '0 行' }}
      </span>
      <span class="spacer"></span>
      <label class="page-size">每页
        <select :value="size" :disabled="busy" aria-label="每页行数"
          @change="load(1, Number(($event.target as HTMLSelectElement).value))">
          <option :value="100">100</option>
          <option :value="500">500</option>
          <option :value="1000">1000</option>
        </select>
      </label>
      <button class="icon-button" type="button" aria-label="上一页" title="上一页" :disabled="busy || page <= 1"
        @click="load(page - 1)"><AppIcon name="ArrowLeft" /></button>
      <span class="page-number" aria-live="polite">第 {{ page }} 页</span>
      <button class="icon-button" type="button" aria-label="下一页" title="下一页" :disabled="busy || !result?.hasNext"
        @click="load(page + 1)"><AppIcon name="ArrowRight" /></button>
    </footer>
    <AppDialog v-if="filterDraft && result" title="筛选表数据" compact @dismiss="filterDraft = undefined">
      <form class="prompt-body" @submit.prevent="filter(filterDraft)">
        <div class="form-grid">
          <label>字段<select v-model="filterDraft.column"><option v-for="column in result.columns" :key="column">{{ column }}</option></select></label>
          <label>条件<select v-model="filterDraft.operator"><option v-for="(name, key) in operators" :key="key" :value="key">{{ name }}</option></select></label>
        </div>
        <label v-if="filterDraft.operator === 'contains' || filterDraft.operator === 'equals'">
          筛选值<input v-model="filterDraft.value" :required="filterDraft.operator === 'contains'" maxlength="1024" />
        </label>
        <footer class="dialog-actions">
          <span class="spacer"></span>
          <button class="button" type="button" @click="filterDraft = undefined">取消</button>
          <button class="button primary" type="submit">应用筛选</button>
        </footer>
      </form>
    </AppDialog>
    <RowEditor v-if="rowEditor && result" :profile-id="profileId" :table="table" :data="result" :row="rowEditor.row"
      @close="rowEditor = undefined" @saved="rowSaved" />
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
