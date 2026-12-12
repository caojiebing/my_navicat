import { afterEach, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import RestoreDatabaseDialog from '../src/components/RestoreDatabaseDialog.vue'
import { desktop } from '../src/desktop'
import type { Profile } from '../src/model'

const profile = { id: 'test', name: 'local', engine: 'mysql' } as Profile
const result = { checking: false, percent: 100, table: 'orders', rows: 13, tables: 1 }
afterEach(() => vi.restoreAllMocks())

async function open() {
  vi.spyOn(desktop, 'catalog').mockResolvedValue(['sys', 'old', 'other'])
  vi.spyOn(desktop, 'pickRestoreFile').mockResolvedValue(['key', 'D:/backup.sql'])
  const wrapper = mount(RestoreDatabaseDialog, { props: { profile, database: 'old' } })
  await flushPromises()
  expect(wrapper.findAll('option').map(item => item.text())).toEqual(['old', 'other'])
  expect(wrapper.get('button[type=submit]').attributes('disabled')).toBeDefined()
  await wrapper.get('.file-picker').trigger('click')
  await flushPromises()
  return wrapper
}

it('blocks name conflicts, retains the selected file, and refreshes a new database after success', async () => {
  const restore = vi.spyOn(desktop, 'restoreDatabase').mockRejectedValueOnce({ kind: 'validation', message: '同名表' })
    .mockResolvedValue(result)
  const dialog = await open()
  await dialog.get('form').trigger('submit')
  await flushPromises()
  expect(dialog.get('[role=alert]').text()).toContain('同名表')
  expect(dialog.emitted('refresh')).toBeUndefined()
  await dialog.get('input[type=checkbox]').setValue(true)
  await dialog.get('input[maxlength]').setValue('old')
  expect(dialog.get('button[type=submit]').attributes('disabled')).toBeDefined()
  await dialog.get('input[maxlength]').setValue('new')
  await dialog.get('form').trigger('submit')
  await flushPromises()
  expect(restore).toHaveBeenLastCalledWith('test', expect.any(String), 'key', 'new', true, expect.any(Function))
  expect(dialog.text()).toContain('13 行')
  expect(dialog.emitted('refresh')).toEqual([[profile, 'new']])
  dialog.unmount()
})

it('prevents dismissal while running and stops the active request', async () => {
  let reject!: (cause: unknown) => void
  const restore = vi.spyOn(desktop, 'restoreDatabase').mockImplementation((id, req, key, db, create, update) => {
    update({ ...result, percent: 60 })
    return new Promise((_, fail) => { reject = fail })
  })
  const cancel = vi.spyOn(desktop, 'cancel').mockImplementation(async () => reject({ kind: 'cancelled', message: '操作已取消' }))
  const dialog = await open()
  await dialog.get('form').trigger('submit')
  expect(dialog.get('progress').attributes('value')).toBe('60')
  await dialog.get('dialog').trigger('cancel')
  expect(dialog.emitted('close')).toBeUndefined()
  await dialog.get('footer button').trigger('click')
  await flushPromises()
  expect(cancel).toHaveBeenCalledWith(restore.mock.calls[0][1])
  expect(dialog.text()).toContain('已停止导入')
  expect(dialog.emitted('busy')).toEqual([[true], [false]])
  dialog.unmount()
})
