import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import TableData from '../src/components/TableData.vue'
import { desktop } from '../src/desktop'

afterEach(() => vi.restoreAllMocks())

it('opens a thousand-row page and fetches subsequent pages from the desktop backend', async () => {
  const table = { database: 'pilot_lab', schema: 'dbo', name: '分页验收' }
  const load = vi.spyOn(desktop, 'tablePage')
    .mockResolvedValueOnce({
      columns: ['id'], rows: Array.from({ length: 1000 }, (_, index) => [String(index + 1)]),
      hasNext: true, stableOrder: true, shortened: false,
    })
    .mockResolvedValueOnce({
      columns: ['id'], rows: [['1001'], ['1002']], hasNext: false, stableOrder: true, shortened: false,
    })
  const view = mount(TableData, { props: { profileId: 'sql', table, refreshKey: 0 } })
  await flushPromises()
  expect(load).toHaveBeenNthCalledWith(1, 'sql', table, 1, 1000)
  expect(view.get<HTMLSelectElement>('select').element.value).toBe('1000')
  expect(view.text()).toContain('第 1–1000 行')
  await view.get('button[aria-label="下一页"]').trigger('click')
  await flushPromises()
  expect(load).toHaveBeenNthCalledWith(2, 'sql', table, 2, 1000)
  expect(view.text()).toContain('第 1001–1002 行')
  expect(view.get('button[aria-label="下一页"]').attributes()).toHaveProperty('disabled')
  view.unmount()
})

it('requires confirmation and sends the selected row complete primary key', async () => {
  const table = { database: 'pilot_lab', schema: 'dbo', name: '分页验收' }
  vi.spyOn(desktop, 'tablePage').mockResolvedValue({
    columns: ['tenant', 'id'], rows: [['A', '7'], ['B', '7']], keyColumns: ['tenant', 'id'],
    rowKeys: [['A', '7'], ['B', '7']], hasNext: false, stableOrder: true, shortened: false,
  })
  const remove = vi.spyOn(desktop, 'deleteRow').mockResolvedValue(undefined)
  const view = mount(TableData, { props: { profileId: 'sql', table, refreshKey: 0 } })
  await flushPromises()
  const trigger = view.get('button[aria-label="删除选中行"]')
  expect(trigger.attributes()).toHaveProperty('disabled')
  await view.get('button[aria-label="选中第 2 行"]').trigger('click')
  await trigger.trigger('click')
  expect(remove).not.toHaveBeenCalled()
  await view.findAll('dialog button').find(button => button.text() === '删除')!.trigger('click')
  await flushPromises()
  expect(remove).toHaveBeenCalledExactlyOnceWith('sql', table, ['tenant', 'id'], ['B', '7'])
  expect(view.find('dialog').exists()).toBe(false)
  view.unmount()
})

it('applies filtering before pagination and saves a NULL edit with the original value', async () => {
  const table = { database: 'pilot_lab', schema: 'dbo', name: '记录' }
  const read = vi.spyOn(desktop, 'tablePage').mockResolvedValue({
    columns: ['tenant', 'body'], rows: [['A', '中文']], keyColumns: ['tenant'],
    rowKeys: [['A']], hasNext: false, stableOrder: true, shortened: false,
    editableColumns: ['body'], insertable: true,
  })
  const save = vi.spyOn(desktop, 'saveRow').mockResolvedValue(undefined)
  const view = mount(TableData, { props: { profileId: 'sql', table, refreshKey: 0 } })
  await flushPromises()
  await view.get('button[aria-label="按 body 排序"]').trigger('click')
  await flushPromises()
  expect(read).toHaveBeenLastCalledWith('sql', table, 1, 1000, { sort: { column: 'body', descending: false } })
  await view.get('button[aria-label="筛选整张表"]').trigger('click')
  await view.get('dialog input').setValue('中文')
  await view.get('dialog form').trigger('submit')
  await flushPromises()
  expect(read).toHaveBeenLastCalledWith('sql', table, 1, 1000, {
    sort: { column: 'body', descending: false },
    filter: { column: 'tenant', operator: 'contains', value: '中文' },
  })
  await view.get('button[aria-label="选中第 1 行"]').trigger('click')
  await view.get('button[aria-label="编辑选中行"]').trigger('click')
  await view.get('dialog select[aria-label="body 值类型"]').setValue('null')
  await view.get('dialog form').trigger('submit')
  await flushPromises()
  expect(save).toHaveBeenCalledExactlyOnceWith('sql', table, {
    mode: 'update', keyColumns: ['tenant'], key: ['A'],
    values: [{ column: 'body', value: null, previous: '中文' }],
  })
  view.unmount()
})

it('copies SQL for the right-clicked row and blocks incomplete previews', async () => {
  const table = { database: 'lab', schema: null, name: 'demo' }
  const data = {
    columns: ['id', 'v'], rows: [['1', 'long…'], ['2', 'ok']], keyColumns: ['id'],
    rowKeys: [['1'], ['2']], hasNext: false, stableOrder: true, shortened: true, truncated: { 0: [1] },
    sqlColumns: ['id', 'v'].map(name => ({ name, primary: name === 'id', writable: true, binary: false, unsupported: false })),
  }
  vi.spyOn(desktop, 'tablePage').mockResolvedValue(data)
  const sql = vi.spyOn(desktop, 'rowSql').mockResolvedValue('UPDATE demo SET v=1 WHERE id=2;')
  const writeText = vi.fn()
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  const view = mount(TableData, { props: { profileId: 'lab', table, refreshKey: 0 } })
  try {
    await flushPromises()
    await view.get('.data-pick-row').trigger('contextmenu')
    const item = (kind: string) => view.findAll('[role=menuitem]').find(b => b.text().includes(kind))!
    expect(item('INSERT').attributes()).toHaveProperty('disabled')
    expect(item('UPDATE').attributes()).toHaveProperty('disabled')
    await view.get('tbody tr:nth-child(2) td').trigger('contextmenu')
    await item('UPDATE').trigger('click')
    await flushPromises()
    expect(sql).toHaveBeenCalledWith(table, data, 1, 'UPDATE')
    expect(writeText).toHaveBeenCalledWith('UPDATE demo SET v=1 WHERE id=2;')
  } finally {
    view.unmount()
    vi.unstubAllGlobals()
  }
})

it('keeps failed inline changes for retry and submits only changed fields', async () => {
  const table = { database: 'lab', schema: null, name: 'demo' }
  vi.spyOn(desktop, 'tablePage').mockResolvedValue({
    columns: ['id', 'body', 'note'], rows: [['1', null, 'keep']], keyColumns: ['id'],
    rowKeys: [['1']], hasNext: false, stableOrder: true, shortened: false, editableColumns: ['body', 'note'],
  })
  const save = vi.spyOn(desktop, 'saveRow').mockRejectedValueOnce(new Error('冲突')).mockResolvedValue(undefined)
  const view = mount(TableData, { props: { profileId: 'lab', table, refreshKey: 0 } })
  await flushPromises()
  const cells = view.findAll('tbody td')
  await cells[0].trigger('dblclick')
  expect(view.find('textarea').exists()).toBe(false)
  await cells[1].trigger('dblclick')
  await view.get('textarea').setValue('新值')
  await view.get('textarea').trigger('keydown', { key: 'Enter' })
  await flushPromises()
  expect(view.get('[role=alert]').text()).toContain('冲突')
  expect(view.get('textarea').element.value).toBe('新值')
  await view.get('textarea').trigger('keydown', { key: 's', ctrlKey: true })
  await flushPromises()
  expect(save).toHaveBeenCalledTimes(2)
  expect(save).toHaveBeenLastCalledWith('lab', table, {
    mode: 'update', keyColumns: ['id'], key: ['1'], values: [{ column: 'body', value: '新值', previous: null }],
  })
  expect(view.find('textarea').exists()).toBe(false)
  await cells[1].trigger('dblclick')
  await view.get('textarea').trigger('keydown', { key: 'Escape' })
  expect(view.find('textarea').exists()).toBe(false)
  view.unmount()
})
