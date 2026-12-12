import { computed, reactive, ref, type Ref } from 'vue'
import type { RowEdit, TablePage } from './model'

type Cells = (string | null)[]
type Change = { row: number; before?: Cells; after?: Cells }

export function useGridDrafts(result: Ref<TablePage | undefined>) {
  const manual = ref(false)
  const draft = ref<{ row: number; column: number; cells: Cells }>()
  const staged = reactive(new Map<number, Cells>())
  const past = ref<Change[][]>([])
  const future = ref<Change[][]>([])
  const currentChanged = computed(() => {
    const active = draft.value
    if (!active) return false
    const before = staged.get(active.row) ?? result.value!.rows[active.row]
    return active.cells.some((cell, index) => cell !== before[index])
  })
  // Keep the original values for optimistic locking even after paging away.
  const parked = reactive(new Map<string, Extract<RowEdit, { mode: 'update' }>>())
  const count = computed(() => parked.size + staged.size)
  const dirty = computed(() => currentChanged.value || count.value > 0)
  function changePage(next: TablePage) {
    const previous = result.value!
    if (JSON.stringify([next.columns, next.keyColumns]) !== JSON.stringify([previous.columns, previous.keyColumns])) {
      throw new Error('字段或主键已变化，请先处理暂存修改')
    }
    stage()
    const pending = new Map(parked)
    for (const edit of pageEdits()) pending.set(JSON.stringify(edit.key), edit)
    const restored = new Map<number, Cells>()
    next.rowKeys?.forEach((key, row) => {
      const id = JSON.stringify(key)
      const update = pending.get(id)
      if (!update) return
      const cells = [...next.rows[row]]
      for (const item of update.values) {
        const col = next.columns.indexOf(item.column)
        if (cells[col] !== item.previous || next.truncated?.[row]?.includes(col)) {
          throw new Error('暂存记录已发生变化，请核对后重新编辑')
        }
        cells[col] = item.value
      }
      restored.set(row, cells)
      pending.delete(id)
    })
    clear()
    pending.forEach((edit, id) => parked.set(id, edit))
    restored.forEach((cells, row) => staged.set(row, cells))
  }
  const canUndo = computed(() => currentChanged.value || past.value.length > 0)
  const canRedo = computed(() => !currentChanged.value && future.value.length > 0)

  function apply(row: number, cells?: Cells) {
    if (cells) staged.set(row, cells)
    else staged.delete(row)
  }

  function stage() {
    if (draft.value && currentChanged.value) {
      const { row, cells } = draft.value
      const after = cells.some((v, i) => v !== result.value!.rows[row][i]) ? cells : undefined
      past.value.push([{ row, before: staged.get(row), after }])
      apply(row, after)
      future.value = []
    }
    draft.value = undefined
  }

  function stageRows(rows: Map<number,Cells>) {
    const batch: Change[] = []
    for (const [row,cells] of rows) {
      const after = cells.some((v,i) => v !== result.value!.rows[row][i]) ? cells : undefined
      batch.push({row,before:staged.get(row),after})
      apply(row,after)
    }
    if (batch.length) {
      past.value.push(batch)
      future.value = []
    }
  }

  function history(redo: boolean) {
    if (redo ? !canRedo.value : !canUndo.value) return
    stage()
    const batch = (redo ? future : past).value.pop()!
    for (const change of batch) apply(change.row, redo ? change.after : change.before)
    const target = redo ? past : future
    target.value.push(batch)
  }

  function clear() {
    draft.value = undefined
    staged.clear()
    parked.clear()
    past.value = []
    future.value = []
  }

  function pageEdits() {
    const data = result.value!
    const rows = new Map(staged)
    if (draft.value) rows.set(draft.value.row, draft.value.cells)
    return Array.from(rows).flatMap(([row, cells]) => {
      const key = data.rowKeys?.[row]
      if (!key?.length) throw new Error('缺少完整主键')
      const values = cells.flatMap((value, i) => {
        const previous = data.rows[row][i]
        return value === previous ? [] : [{ column: data.columns[i], value, previous }]
      })
      return values.length ? [{ mode: 'update' as const, keyColumns: data.keyColumns ?? [], key, values }] : []
    })
  }

  const edits = () => [...parked.values(), ...pageEdits()]
  return { manual, draft, staged, count, changePage, dirty, canUndo, canRedo, history, stage, stageRows, clear, edits }
}
