<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import type { GridSort } from '../model'
import { gridText } from '../grid-text'
import ActionMenu, { type MenuItem } from './ActionMenu.vue'
import AppIcon from './AppIcon.vue'

type Point = { row: number; col: number }
const props = withDefaults(defineProps<{
  data: { columns: string[]; rows: (string | null)[][] }
  label: string
  offset?: number
  locked?: boolean
  sorts?: GridSort[]
  disableSort?: boolean
  localSort?: { col: number; descending: boolean } | null
  editable?: boolean
  actions?: MenuItem[]
}>(), { offset: 0 })
const emit = defineEmits<{
  select: [row: number]
  context: [column?: number]
  sort: [name: string, append: boolean, column: number]
  edit: [row: number, col: number]
  editRow: [row: number]
  paste: [row: number, col: number, text: string]
}>()
const box = ref<HTMLElement>()
const scroll = ref(0)
const start = computed(() => Math.max(0, Math.floor(scroll.value / 31) - 8))
const shown = computed(() => props.data.rows.slice(start.value, start.value + 100))
const remaining = computed(() => Math.max(0, props.data.rows.length - start.value - shown.value.length))
const anchor = ref<Point>()
const cursor = ref<Point>()
const menu = ref<{ x: number; y: number; header?: number }>()
const message = ref('')
watch(message, (value, _, cleanup) => {
  if (!value) return
  const timer = window.setTimeout(() => { message.value = '' }, 2200)
  cleanup(() => window.clearTimeout(timer))
})
const widths = ref<number[]>([])
const pinned = ref<number>()
const sizing = ref<{ col: number; x: number; width: number }>()
const sortBy = computed(() => new Map(props.sorts?.map((item, i) => [item.column, { ...item, priority: i + 1 }])))
function order(name: string, col: number) {
  if (props.localSort !== undefined) return props.localSort?.col === col ? props.localSort : undefined
  return sortBy.value.get(name)
}
const total = computed(() => widths.value.reduce((sum, width) => sum + width, 68))
const range = computed(() => {
  const a = anchor.value, b = cursor.value
  if (!a || !b) return
  return { first: Math.min(a.row, b.row), last: Math.max(a.row, b.row),
    left: Math.min(a.col, b.col), right: Math.max(a.col, b.col) }
})

function resetScroll() {
  scroll.value = 0
  if (box.value) box.value.scrollTop = 0
}
defineExpose({ resetScroll, box })
watch(() => JSON.stringify(props.data.columns), () => {
  widths.value = props.data.columns.map(name => Math.max(128, Math.min(280, name.length * 10 + 52)))
  pinned.value = undefined
}, { immediate: true })
watch(() => props.data, () => {
  anchor.value = cursor.value = menu.value = undefined
  message.value = ''
  if (!props.editable) resetScroll()
})

function inside(row: number, col: number) {
  const s = range.value
  return !!s && row >= s.first && row <= s.last && col >= s.left && col <= s.right
}
function select(row: number, col: number, extend = false) {
  if (props.locked || !props.data.rows.length || !props.data.columns.length) return
  if (!extend || !anchor.value) anchor.value = { row, col }
  cursor.value = { row, col }
  message.value = ''
  emit('select', row)
  box.value?.focus({ preventScroll: true })
}
function selectRow(row: number, extend = false) {
  select(extend && anchor.value ? anchor.value.row : row, 0)
  select(row, props.data.columns.length - 1, true)
}
function context(event: MouseEvent, row: number, col?: number) {
  if (props.locked) return
  if (col === undefined) selectRow(row)
  else if (!inside(row, col)) select(row, col)
  else emit('select', row)
  emit('context', col)
  menu.value = { x: event.clientX, y: event.clientY }
}
async function copy(headers = false) {
  const s = range.value
  if (!s) return
  const rows = props.data.rows.slice(s.first, s.last + 1).map(row => row.slice(s.left, s.right + 1))
  if (headers) rows.unshift(props.data.columns.slice(s.left, s.right + 1))
  try {
    await navigator.clipboard.writeText(gridText(rows))
    message.value = '已复制选区'
  } catch {
    message.value = '剪贴板写入失败'
  }
}
function paste(event: ClipboardEvent) {
  const s = range.value
  if (!props.editable || props.locked || !s || event.target !== box.value) return
  event.preventDefault()
  emit('paste', s.first, s.left, event.clipboardData?.getData('text/plain') ?? '')
}
function resize(col: number, value: number) {
  widths.value[col] = Math.min(900, Math.max(80, Math.round(value)))
}
function fit(col: number) {
  const ctx = document.createElement('canvas').getContext('2d')
  if (!ctx || !box.value) return
  const style = getComputedStyle(box.value)
  ctx.font = style.fontSize + ' ' + style.fontFamily
  let width = ctx.measureText(props.data.columns[col]).width + 56
  for (const row of props.data.rows) {
    width = Math.max(width, ctx.measureText((row[col] ?? 'NULL').slice(0, 512)).width + 30)
    if (width >= 900) break
  }
  resize(col, width)
}
function beginResize(event: PointerEvent, col: number) {
  const target = event.currentTarget as HTMLElement
  target.setPointerCapture(event.pointerId)
  sizing.value = { col, x: event.clientX, width: widths.value[col] }
}
function drag(event: PointerEvent) {
  const size = sizing.value
  if (size) resize(size.col, size.width + event.clientX - size.x)
}
const items = computed<MenuItem[]>(() => {
  const col = menu.value?.header
  if (col !== undefined) return [
    { label: pinned.value === col ? '取消固定' : '固定此列', icon: 'Pin',
      action: () => { pinned.value = pinned.value === col ? undefined : col } },
    { label: '自动调整列宽', icon: 'Columns3', action: () => fit(col) },
  ]
  return [
    { label: '复制选区', shortcut: 'Ctrl C', icon: 'Copy', action: () => copy() },
    { label: '复制选区及列名', icon: 'Copy', action: () => copy(true) },
    ...(props.actions ?? []),
  ]
})
async function key(event: KeyboardEvent) {
  if (props.locked || event.target !== box.value || !props.data.rows.length) return
  const ctrl = event.ctrlKey || event.metaKey
  const { row, col } = cursor.value ?? { row: 0, col: 0 }
  const last = props.data.columns.length - 1
  const end = props.data.rows.length - 1
  if (event.key === 'Escape') {
    message.value = ''
    return
  }
  if (ctrl && event.key.toLowerCase() === 'c' && cursor.value) {
    event.preventDefault()
    return copy(event.shiftKey)
  }
  if (ctrl && event.key.toLowerCase() === 'a') {
    event.preventDefault()
    select(0, 0)
    return select(end, last, true)
  }
  if (event.key === 'F2' && props.editable) {
    event.preventDefault()
    return emit('edit', row, col)
  }
  const moves: Record<string, number[]> = {
    ArrowUp: [row - 1, col], ArrowDown: [row + 1, col], ArrowLeft: [row, col - 1], ArrowRight: [row, col + 1],
    Home: [ctrl ? 0 : row, 0], End: [ctrl ? end : row, last],
  }
  if (event.key === 'Tab' && cursor.value && !ctrl) {
    const n = row * (last + 1) + col + (event.shiftKey ? -1 : 1)
    if (n < 0 || n >= props.data.rows.length * (last + 1)) return
    moves.Tab = [Math.floor(n / (last + 1)), n % (last + 1)]
  }
  const move = moves[event.key]
  if (!move) return
  event.preventDefault()
  const r = Math.min(end, Math.max(0, move[0])), c = Math.min(last, Math.max(0, move[1]))
  select(r, c, event.shiftKey && event.key !== 'Tab')
  const el = box.value!
  if (r * 31 < el.scrollTop) el.scrollTop = r * 31
  else if ((r + 2) * 31 > el.scrollTop + el.clientHeight) el.scrollTop = (r + 2) * 31 - el.clientHeight
  scroll.value = el.scrollTop
  await nextTick()
  const cell = el.querySelector<HTMLElement>('td[data-current]')
  if (cell && c !== pinned.value) {
    const margin = 68 + (pinned.value === undefined ? 0 : widths.value[pinned.value])
    const x = cell.getBoundingClientRect().left - el.getBoundingClientRect().left
    if (x < margin) el.scrollLeft += x - margin
    else if (x + cell.offsetWidth > el.clientWidth) el.scrollLeft += x + cell.offsetWidth - el.clientWidth
  }
}
</script>

<template>
  <div ref="box" class="object-scroll data-scroll" tabindex="0" :aria-label="label" @keydown="key" @paste="paste"
    @scroll.passive="scroll = ($event.currentTarget as HTMLElement).scrollTop">
    <span v-if="message" class="grid-feedback" role="status"><span>{{ message }}</span></span>
    <table class="object-table data-table" :aria-label="label" :style="{ width: total + 'px' }">
      <colgroup><col style="width:68px"><col v-for="(width, i) in widths" :key="i" :style="{ width: width + 'px' }"></colgroup>
      <thead><tr>
        <th scope="col" class="data-row-number">行号</th>
        <th v-for="(name, col) in data.columns" :key="col" scope="col" :title="name" :class="{ fixed: pinned === col }"
          :aria-sort="order(name, col) ? (order(name, col)?.descending ? 'descending' : 'ascending') : undefined"
          @contextmenu.prevent="menu = { x: $event.clientX, y: $event.clientY, header: col }">
          <button v-if="editable || localSort !== undefined" class="table-sort grid-sort" type="button" :disabled="locked || disableSort" :title="editable ? '单击排序，Shift 单击追加排序' : '排序已加载结果'"
            :aria-label="'按 ' + name + ' 排序'" @click="emit('sort', name, $event.shiftKey, col)">
            <span>{{ name }}</span>
            <AppIcon v-if="order(name, col)" :name="order(name, col)?.descending ? 'ArrowDown' : 'ArrowUp'" :size="13" />
            <span v-if="sortBy.size > 1 && sortBy.has(name)">{{ sortBy.get(name)?.priority }}</span>
          </button>
          <template v-else>{{ name }}</template>
          <AppIcon v-if="pinned === col" name="Pin" :size="12" />
          <span class="grip" title="拖动调整列宽，双击自适应" @pointerdown.prevent="beginResize($event, col)"
            @pointermove="drag" @lostpointercapture="sizing = undefined" @dblclick.stop="fit(col)"></span>
        </th>
      </tr></thead>
      <tbody>
        <tr v-if="start" class="data-spacer" aria-hidden="true"><td :style="{ height: start * 31 + 'px' }" :colspan="widths.length + 1"></td></tr>
        <tr v-for="(row, i) in shown" :key="start + i" @contextmenu.prevent="context($event, start + i)">
          <th scope="row" class="data-row-number">
            <button class="data-pick-row" type="button" tabindex="-1" :aria-pressed="cursor?.row === start + i" :disabled="locked"
              :aria-label="'选中第 ' + (offset + start + i + 1) + ' 行'" @click="selectRow(start + i, $event.shiftKey)"
              @dblclick="emit('editRow', start + i)">{{ offset + start + i + 1 }}</button>
          </th>
          <td v-for="(cell, col) in row" :key="col" :class="{ marked: inside(start + i, col), fixed: pinned === col }"
            :data-current="cursor?.row === start + i && cursor.col === col ? '' : undefined"
            @mousedown.left="!locked && ($event.preventDefault(), select(start + i, col, $event.shiftKey))"
            @mouseenter="!sizing && $event.buttons === 1 && anchor && select(start + i, col, true)"
            @dblclick="emit('edit', start + i, col)" @contextmenu.stop.prevent="context($event, start + i, col)">
            <slot name="cell" :row="start + i" :column="col" :cell="cell">
              <span :class="{ 'data-null muted': cell === null }" :title="cell ?? undefined">{{ cell ?? 'NULL' }}</span>
            </slot>
          </td>
        </tr>
        <tr v-if="remaining" class="data-spacer" aria-hidden="true"><td :style="{ height: remaining * 31 + 'px' }" :colspan="widths.length + 1"></td></tr>
      </tbody>
    </table>
    <slot v-if="!data.rows.length" />
    <ActionMenu v-if="menu" v-bind="menu" :items="items" @close="menu = undefined" />
  </div>
</template>

<style scoped>
.data-scroll { position: relative; }
.data-table .grid-sort { max-width: calc(100% - 5px); }
.data-table th.fixed .grid-sort { max-width: calc(100% - 18px); }
.data-table td:not(.fixed):has(.field-value) { position: relative; }
.data-table td.marked { background: var(--accent-soft); }
.data-table td[data-current] { outline: 2px solid var(--accent); outline-offset: -2px; }
.data-table .fixed { position: sticky; left: 68px; z-index: 1; border-right: 1px solid var(--line-deep); }
.data-table td.fixed:not(.marked) { background: var(--panel); }
.data-table thead .fixed, .data-table thead th { z-index: 2; }
.data-table thead .fixed { z-index: 3; }
.data-table tbody th { z-index: 1; }
.data-table thead th.data-row-number { z-index: 4; }
.grip { position: absolute; width: 7px; inset: 0 0 0 auto; border-right: 1px solid var(--line-deep); cursor: col-resize; touch-action: none; }
.grip:hover { background: var(--accent-soft); }
.grid-feedback { position: sticky; float: left; width: 0; height: 0; top: 34px; left: 8px; white-space: nowrap; z-index: 4; pointer-events: none; }
.grid-feedback span { padding: 3px 8px; background: var(--chrome); border: 1px solid var(--line-deep); }
</style>
