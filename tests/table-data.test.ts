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

it.each(['td', '.data-pick-row'])('copies selected INSERTs in order from %s', async target => {
  const table = { database: 'lab', schema: null, name: 'demo' }
  vi.spyOn(desktop, 'tablePage').mockResolvedValue({
    columns: ['id'], rows: [['1'], ['2'], ['3']], keyColumns: ['id'],
    rowKeys: [['1'], ['2'], ['3']], hasNext: false, stableOrder: true, shortened: false,
    sqlColumns: [{ name: 'id', primary: true, writable: true, binary: false, unsupported: false }],
  })
  vi.spyOn(desktop, 'rowSql').mockImplementation(async (_, data, i, kind) =>
    `${kind} INTO demo VALUES (${data.rows[i][0]});`)
  const writeText = vi.fn()
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  const view = mount(TableData, { props: { profileId: 'lab', table, refreshKey: 0 } })
  try {
    await flushPromises()
    const picks = view.findAll('.data-pick-row')
    await picks[2].trigger('click')
    await picks[1].trigger('click', { shiftKey: true })
    await view.get('tbody tr:nth-child(3) ' + target).trigger('contextmenu')
    await view.findAll('[role=menuitem]').find(b => b.text().includes('INSERT'))!.trigger('click')
    await flushPromises()
    expect(writeText).toHaveBeenCalledExactlyOnceWith('INSERT INTO demo VALUES (2);\nINSERT INTO demo VALUES (3);')
  } finally {
    view.unmount()
    vi.unstubAllGlobals()
  }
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
    const picks = view.findAll('.data-pick-row')
    await picks[1].trigger('click')
    await picks[0].trigger('click', { shiftKey: true })
    await picks[1].trigger('contextmenu')
    expect(item('INSERT').attributes()).toHaveProperty('disabled')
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

it('validates the entire paste before opening a preview and retains failed changes', async () => {
  const table = { database: 'lab', schema: null, name: 'demo' }
  vi.spyOn(desktop, 'tablePage').mockResolvedValue({
    columns: ['id', 'name', 'note'], rows: [['1', 'a', null], ['2', 'b', 'old']], keyColumns: ['id'],
    rowKeys: [['1'], ['2']], hasNext: false, stableOrder: true, shortened: true,
    editableColumns: ['id', 'name', 'note'], truncated: [[], [2]],
  })
  const save = vi.spyOn(desktop, 'saveRows').mockRejectedValueOnce(new Error('原值冲突')).mockResolvedValue(undefined)
  const view = mount(TableData, { props: { profileId: 'lab', table, refreshKey: 0 } })
  await flushPromises()
  const paste = (text: string) => view.get('.data-scroll').trigger('paste', { clipboardData: { getData: () => text } })
  await view.get('tbody td').trigger('mousedown', { button: 0 })
  await paste('3')
  expect(view.get('[role=alert]').text()).toContain('主键')
  await view.findAll('tbody td')[1].trigger('mousedown', { button: 0 })
  await paste('a\nb\nc')
  expect(view.get('[role=alert]').text()).toContain('超出')
  await paste('x\t1\ny\t2')
  expect(view.get('[role=alert]').text()).toContain('截断')
  expect(view.find('dialog').exists()).toBe(false)
  await paste('x\ny\n')
  expect(view.get('dialog').text()).toContain('2 处修改')
  expect(save).not.toHaveBeenCalled()
  await view.get('dialog .primary').trigger('click')
  await flushPromises()
  expect(view.get('dialog').text()).toContain('原值冲突')
  expect(save).toHaveBeenCalledWith('lab', table, [
    { mode: 'update', keyColumns: ['id'], key: ['1'], values: [{ column: 'name', previous: 'a', value: 'x' }] },
    { mode: 'update', keyColumns: ['id'], key: ['2'], values: [{ column: 'name', previous: 'b', value: 'y' }] },
  ])
  await view.get('dialog .primary').trigger('click')
  await flushPromises()
  expect(view.find('dialog').exists()).toBe(false)
  view.unmount()
})

it('combines filters, excludes NULL and adds or removes secondary sorts', async () => {
  const table = { database: 'lab', schema: null, name: 'demo' }
  const read = vi.spyOn(desktop, 'tablePage').mockResolvedValue({
    columns: ['id', 'name'], rows: [['1', null]], hasNext: false, stableOrder: true, shortened: false,
  })
  const view = mount(TableData, { props: { profileId: 'lab', table, refreshKey: 0 } })
  await flushPromises()
  await view.get('[aria-label="按 id 排序"]').trigger('click')
  await flushPromises()
  const append = async () => {
    await view.get('[aria-label="按 name 排序"]').trigger('click', { shiftKey: true })
    await flushPromises()
  }
  await append()
  expect(read.mock.lastCall?.[4]?.sorts?.map(item => item.column)).toEqual(['id', 'name'])
  await append()
  expect(read.mock.lastCall?.[4]?.sorts?.[1].descending).toBe(true)
  await append()
  expect(read.mock.lastCall?.[4]?.sort).toEqual({ column: 'id', descending: false })
  await view.get('[aria-label="筛选整张表"]').trigger('click')
  await view.get('dialog input').setValue('1')
  await view.findAll('dialog button').find(b => b.text() === '添加条件')!.trigger('click')
  await view.get('[aria-label="组合方式"]').setValue('true')
  await view.findAll('dialog input')[1].setValue('2')
  await view.get('dialog form').trigger('submit')
  await flushPromises()
  await view.findAll('tbody td')[1].trigger('contextmenu')
  await view.findAll('[role=menuitem]').find(b => b.text() === '排除当前值')!.trigger('click')
  await flushPromises()
  expect(read.mock.lastCall?.[4]?.filters).toEqual([
    { column: 'id', operator: 'contains', value: '1' },
    { column: 'id', operator: 'contains', value: '2', or: true },
    { column: 'name', operator: 'isNotNull', value: '' },
  ])
  view.unmount()
})

it('stages edits by row, undoes and redoes, and retries with original values', async () => {
  const table = { database: 'lab', schema: null, name: 'demo' }
  vi.spyOn(desktop, 'tablePage').mockResolvedValue({
    columns: ['id', 'note'], rows: [['1', null], ['2', 'old']], keyColumns: ['id'],
    rowKeys: [['1'], ['2']], hasNext: false, stableOrder: true, shortened: false, editableColumns: ['id', 'note'],
  })
  const save = vi.spyOn(desktop, 'saveRows').mockRejectedValueOnce(new Error('原值冲突')).mockResolvedValue(undefined)
  const view = mount(TableData, { props: { profileId: 'lab', table, refreshKey: 0 } })
  await flushPromises()
  await view.findAll('button').find(b => b.text() === '批量编辑')!.trigger('click')
  await view.get('tbody td').trigger('dblclick')
  expect(view.find('textarea').exists()).toBe(false)
  for (const i of [1, 3]) {
    await view.findAll('tbody td')[i].trigger('dblclick')
    await view.get('textarea').setValue(String(i))
    await view.get('textarea').trigger('keydown', { key: 'Enter' })
  }
  expect(save).not.toHaveBeenCalled()
  expect(view.findAll('.pending-cell')).toHaveLength(2)
  await view.trigger('keydown', { key: 'z', ctrlKey: true })
  expect(view.findAll('.pending-cell')).toHaveLength(1)
  await view.trigger('keydown', { key: 'y', ctrlKey: true })
  await view.trigger('keydown', { key: 's', ctrlKey: true })
  await flushPromises()
  expect(view.get('[role=alert]').text()).toContain('原值冲突')
  expect(view.findAll('.pending-cell')).toHaveLength(2)
  expect(save).toHaveBeenCalledWith('lab', table, [
    { mode: 'update', keyColumns: ['id'], key: ['1'], values: [{ column: 'note', previous: null, value: '1' }] },
    { mode: 'update', keyColumns: ['id'], key: ['2'], values: [{ column: 'note', previous: 'old', value: '3' }] },
  ])
  await view.trigger('keydown', { key: 's', ctrlKey: true })
  await flushPromises()
  expect(view.find('.pending-cell').exists()).toBe(false)
  expect(view.emitted('pending')?.at(-1)).toEqual([false, false, false])
  view.unmount()
})

it('stages a paste as a single undoable change and previews without submitting', async () => {
  const table = {database:'db',name:'t',schema:null}
  vi.spyOn(desktop,'tablePage').mockResolvedValue({
    columns:['id','note'], rows:[['1','a'],['2','b']], keyColumns:['id'],rowKeys:[['1'],['2']],
    hasNext:false,stableOrder:true,shortened:false,editableColumns:['note'],
  })
  const save = vi.spyOn(desktop,'saveRows')
  const view = mount(TableData,{props:{profileId:'p',table,refreshKey:0}})
  await flushPromises()
  await view.findAll('button').find(b=>b.text()==='批量编辑')!.trigger('click')
  await view.findAll('tbody td')[1].trigger('mousedown',{button:0})
  await view.get('.data-scroll').trigger('paste',{clipboardData:{getData:()=> 'new1\nnew2'}})
  expect(view.text()).toContain('new2')
  await view.get('[aria-label="撤销"]').trigger('click')
  expect(view.text()).not.toContain('new1')
  await view.get('[aria-label="重做"]').trigger('click')
  await view.get('[aria-label="查看待提交修改"]').trigger('click')
  expect(view.get('dialog').text()).toContain('2 处修改')
  expect(save).not.toHaveBeenCalled()
  view.unmount()
})
