import { createPinia, setActivePinia } from 'pinia'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import { readImport, readTable } from '../src/data-tools'
import { desktop } from '../src/desktop'
import { type TablePage } from '../src/model'
import DataTransfer from '../src/components/DataTransfer.vue'

afterEach(() => vi.restoreAllMocks())

function csv(text: string) {
  const data = new TextEncoder().encode(text)
  return { name: 'input.csv', size: data.length, arrayBuffer: async () => data.buffer,
    slice: (a: number, b: number) => ({ arrayBuffer: async () => data.slice(a,b).buffer }) } as File
}
it('preserves a UTF-8 character split across a quoted multiline CSV chunk', async () => {
  const head = 'id,note\r\n1,"'
  const value = 'x'.repeat(256 * 1024 - head.length - 1) + '中\n文'
  const data = await readImport(csv(head + value + '"\r\n2,尾'))
  expect(data.rows).toEqual([['1',value],['2','尾']])
})
it('rejects broken records instead of submitting a partial CSV', async () => {
  await expect(readImport(csv('a,b\n1,2\n3,"unclosed'))).rejects.toThrow()
  await expect(readImport(csv('a,b\n1,2\n3,4,5\n'))).rejects.toThrow()
  await expect(readImport(csv('a,a\n1,2'))).rejects.toThrow('重复')
})
function page(n: number): TablePage {
  const rows = Array.from({length: n === 1 ? 1000 : 2}, (_,i) => [String((n-1)*1000 + i + 1)])
  return { columns: ['id'], rows, keyColumns: ['id'], rowKeys: rows, stableOrder: true,
    shortened: false, hasNext: n === 1, insertable: true, editableColumns: ['id'] }
}
it('rejects inconsistent multi-page results and reports cumulative progress', async () => {
  const progress = vi.fn()
  const result = await readTable(async n => page(n), progress)
  expect(result.rows.length).toBe(1002)
  expect(progress.mock.calls).toEqual([[1000],[1002]])
  await expect(readTable(async n => ({...page(n), stableOrder:false}),progress)).rejects.toThrow('稳定')
  await expect(readTable(async n => ({...page(n), shortened:n===2}),progress)).rejects.toThrow('截断')
  await expect(readTable(async n => ({...page(n), columns:[String(n)]}),progress)).rejects.toThrow('结构')
  await expect(readTable(async n => ({...page(n), rowKeys:[['1'],['1']]}),progress)).rejects.toThrow('重复')
})
it('resumes only uncommitted rows after explicit verification of a lost response', async () => {
  setActivePinia(createPinia())
  vi.spyOn(desktop,'tablePage').mockImplementation(async (_id,_table,n) => page(n))
  const save = vi.spyOn(desktop,'saveRows').mockResolvedValueOnce()
    .mockRejectedValueOnce({ kind:'timeout',message:'超时' }).mockResolvedValueOnce()
  const view = mount(DataTransfer, { props:{mode:'跨库传输'}, global:{ stubs: { ScopePicker:true, DataGrid:true } } })
  view.findAllComponents({name:'ScopePicker'}).forEach((picker,i) => picker.vm.$emit('change',
    {id:'dev',table:{database:'lab',schema:null,name:'t'+i}}))
  const click = async (name: string) => {
    await view.findAll('button').find(b => b.text() === name)!.trigger('click')
    await flushPromises()
  }
  await flushPromises()
  await click('读取字段')
  await click('预览 1002 行')
  await click('确认新增')
  expect(view.text()).toContain('1001–1002')
  await click('从第 1001 行继续')
  expect(save).toHaveBeenCalledTimes(2)
  await view.get('input[type=checkbox]').setValue(true)
  await click('从第 1001 行继续')
  expect(save.mock.calls.map(c => c[2].length)).toEqual([1000,2,2])
  expect(save.mock.calls[2][2][0].values[0].value).toBe('1001')
  expect(view.text()).toContain('已新增 1002 行')
  view.unmount()
})

it('restores mapping and empty string settings only for a matching target', async()=>{
  setActivePinia(createPinia())
  vi.spyOn(desktop,'tablePage').mockImplementation(async (_id,_table,n)=>page(n))
  async function load(name:string) {
    const view = mount(DataTransfer,{props:{mode:'跨库传输'},global:{stubs:{ScopePicker:true,DataGrid:true}}})
    view.findAllComponents({name:'ScopePicker'}).forEach((picker,i)=>picker.vm.$emit('change',
      {id:'dev',table:{database:'lab',schema:null,name:i?name:'source'}}))
    await flushPromises()
    await view.get('button.primary').trigger('click')
    await flushPromises()
    return view
  }
  const first=await load('dest')
  await first.get('input[type=checkbox]').setValue(true)
  await first.findAll('button').find(b=>b.text()==='保存映射')!.trigger('click')
  first.unmount()
  for (const name of ['dest','other']) {
    const view=await load(name)
    expect((view.get('input[type=checkbox]').element as HTMLInputElement).checked).toBe(name==='dest')
    view.unmount()
  }
})
