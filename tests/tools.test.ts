import { afterEach, expect, it, vi } from 'vitest'
import { ref } from 'vue'
import { compareRows, differences, inserts, readImport } from '../src/data-tools'
import { useGridDrafts } from '../src/grid-drafts'
import { nativeCommand, tasks, tick } from '../src/backup'
import { newDraft, type Field, type TablePage } from '../src/model'
import { desktop } from '../src/desktop'
import { createIndexSql } from '../src/table-design'

afterEach(() => { vi.restoreAllMocks(); tasks.value = [] })

const page = (id: string, text: string): TablePage => ({
  rows: [[id,text]], columns: ['id','note'], rowKeys: [[id]], keyColumns: ['id'], editableColumns: ['note'],
  shortened: false, stableOrder: true, hasNext: false,
})

it('carries original values across pages and refuses conflicts', () => {
  const source = ref(page('1','old'))
  const grid = useGridDrafts(source)
  grid.manual.value = true
  grid.draft.value = { row: 0, column: 1, cells: ['1','new'] }
  const second = page('2','other')
  grid.changePage(second)
  source.value = second
  expect(grid.dirty.value).toBe(true)
  expect(grid.staged.size).toBe(0)
  grid.draft.value = { row: 0, column: 1, cells: ['2','last'] }
  expect(() => grid.changePage(page('1','changed'))).toThrow('变化')
  expect(grid.edits()).toHaveLength(2)
  const first = page('1','old')
  grid.changePage(first)
  source.value = first
  expect(grid.staged.get(0)).toEqual(['1','new'])
  expect(grid.edits()[1].values).toEqual([{ column:'note', previous:'old', value:'new' }])
  grid.clear()
  expect(grid.dirty.value).toBe(false)
})

it('reads quoted multiline CSV and keeps precision, empty and NULL distinct', async () => {
  const file = { name: 'test.csv', size: 123, arrayBuffer: async () =>
    new TextEncoder().encode('id,note,last\n10000000000000001,"aa,bb\ncc",').buffer } as File
  const data = await readImport(file)
  expect(data.rows[0]).toEqual(['10000000000000001','aa,bb\ncc',''])
  expect(inserts(data,['id','','last'],true)[0].values[1].value).toBeNull()
  expect(inserts(data,['id','','last'],false)[0].values[1].value).toBe('')
  expect(() => inserts(data,['id','id',''],false)).toThrow('重复')
})

it('rejects incomplete comparisons', () => {
  expect(compareRows(page('1','a'),page('1','b'))).toEqual([['["1"]','值不同','note']])
  expect(compareRows(page('1','a'),page('2','a'))).toHaveLength(2)
  expect(() => compareRows(page('1','a'),{...page('1','b'),hasNext:true})).toThrow('整表')
  const field = { name:'id', dataType:'integer', nullable:false } as Field
  expect(differences([field],[{...field,nullable:true}])).toHaveLength(1)
})

it('respects index order and rejects invalid includes', () => {
  const table = { database:'lab',schema:'dbo',name:'orders' }
  expect(createIndexSql('sqlServer',table,'ix',['a','b'],false,['a'],['c'])).toContain('([a] DESC, [b]) INCLUDE ([c])')
  expect(() => createIndexSql('postgres',table,'ix',['a'],false,[],['a'])).toThrow()
})

it('runs only one backup in the same minute and skips offline profiles', async () => {
  tasks.value = [{ id:'dev',database:'lab',time:'08:30' }]
  const service = vi.spyOn(desktop,'scheduledBackup').mockResolvedValue({path:'session.sql',rows:10,tables:1})
  const now = new Date(2026,1,1,8,30)
  await tick([],now)
  expect(service).not.toHaveBeenCalled()
  await Promise.all([tick(['dev'],now),tick(['dev'],now)])
  expect(service).toHaveBeenCalledTimes(1)
  expect(tasks.value[0].status).toContain('session.sql')
})

it('quotes native client arguments and preserves verified TLS', () => {
  const p = {...newDraft('postgres').config,id:'dev',hasPassword:true}
  const command = nativeCommand(p,"order's",'D:\\backup folder\\night.dump',false)
  expect(command).toContain('verify-full')
  expect(command).toContain('Test-Path')
  expect(command).toContain('--password')
  expect(() => nativeCommand(p,'db','night\nfile',true)).toThrow()
})
