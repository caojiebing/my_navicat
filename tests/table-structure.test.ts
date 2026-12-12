import { mount, flushPromises } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import TableStructure from '../src/components/TableStructure.vue'
import TableRules from '../src/components/TableRules.vue'
import { desktop } from '../src/desktop'

afterEach(() => vi.restoreAllMocks())
const table = {database:'lab', schema:null, name:'orders'}
const fields = ['customer','tenant'].map(name => ({
  name, dataType:'int',definition:'int',nullable:false,primary:null,defaultValue:null,
  comment:null,identity:false,generated:false,unsupported:false,
}))

it('reuses index fields and previews the new key order without running SQL', async () => {
  vi.spyOn(desktop,'loadStructure').mockResolvedValue(fields)
  vi.spyOn(desktop,'loadIndexes').mockResolvedValue(fields.map(f => ({
    name:'old',method:'BTREE',column:f.name,primary:false,unique:true,included:false,
  })))
  const run = vi.spyOn(desktop,'query')
  const wrapper = mount(TableStructure,{props:{profileId:'p',table,engine:'mysql',refreshKey:0}})
  await flushPromises()
  await wrapper.findAll('button').find(b=>b.text()==='索引')!.trigger('click')
  await flushPromises()
  await wrapper.get('[aria-label="复用索引字段"]').trigger('click')
  await wrapper.get('form input').setValue('next')
  await wrapper.findAll('[aria-label="下移索引字段"]')[0].trigger('click')
  await wrapper.get('form').trigger('submit')
  expect(wrapper.get('pre').text()).toContain('CREATE UNIQUE INDEX `next` ON `lab`.`orders` (`tenant`, `customer`)')
  expect(run).not.toHaveBeenCalled()
  wrapper.unmount()
})

it('blocks SET NULL for non-nullable foreign keys', async () => {
  vi.spyOn(desktop,'inspect').mockResolvedValue([])
  vi.spyOn(desktop,'queryObjects').mockResolvedValue([])
  const preview = vi.spyOn(desktop,'designSql')
  const wrapper = mount(TableRules,{props:{profileId:'p',table,fields}})
  await flushPromises()
  await wrapper.get('.object-actions button').trigger('click')
  await wrapper.get('select').setValue('FOREIGN KEY')
  await flushPromises()
  await wrapper.get('fieldset input').setValue(true)
  await wrapper.findAll('select')[2].setValue('SET NULL')
  await wrapper.get('form').trigger('submit')
  expect(wrapper.get('[role=alert]').text()).toContain('SET NULL')
  expect(preview).not.toHaveBeenCalled()
  wrapper.unmount()
})
