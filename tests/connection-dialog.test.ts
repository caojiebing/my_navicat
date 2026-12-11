import { createPinia } from 'pinia'
import { flushPromises, mount } from '@vue/test-utils'
import { beforeEach, expect, it, vi } from 'vitest'
import { desktop } from '../src/desktop'
import { newDraft, type Draft } from '../src/model'
import ConnectionDialog from '../src/components/ConnectionDialog.vue'

beforeEach(() => {
  vi.restoreAllMocks()
  vi.spyOn(desktop, 'available').mockReturnValue(true)
})

it('defaults to disabled TLS when testing and saving a new MySQL connection', async () => {
  const test = vi.spyOn(desktop, 'test').mockResolvedValue(undefined)
  const save = vi.spyOn(desktop, 'save').mockImplementation(async (draft: Draft) => ({
    ...draft.config, id: 'saved', hasPassword: draft.savePassword,
  }))
  const wrapper = mount(ConnectionDialog, { props: { engine: 'mysql', groups: ['本地'] }, global: { plugins: [createPinia()] } })
  const fields = wrapper.findAll('input')
  await fields[0].setValue('本地数据库')
  await fields[1].setValue('本地')
  await wrapper.get('input[type="password"]').setValue('temporary')
  expect(wrapper.get<HTMLSelectElement>('select:has(option[value="disabled"])').element.value).toBe('disabled')
  await wrapper.findAll('button').find(button => button.text() === '测试连接')!.trigger('click')
  await flushPromises()
  expect(test).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({ config: expect.objectContaining({ tls: 'disabled' }) }),
    expect.any(String),
  )
  await wrapper.get('form').trigger('submit')
  await flushPromises()
  expect(save).toHaveBeenCalledExactlyOnceWith({
    ...newDraft('mysql'), config: { ...newDraft('mysql').config, name: '本地数据库', group: '本地', tls: 'disabled' },
    password: 'temporary', savePassword: true,
  })
  expect(wrapper.emitted('close')).toHaveLength(1)
  wrapper.unmount()
})

it('sends cancellation to the native test request', async () => {
  let reject: (error: unknown) => void = () => {}
  vi.spyOn(desktop, 'test').mockReturnValue(new Promise((_resolve, notify) => { reject = notify }))
  const cancel = vi.spyOn(desktop, 'cancel').mockImplementation(async () => {
    reject({ kind: 'cancelled', message: '操作已取消' })
  })
  const wrapper = mount(ConnectionDialog, { props: { engine: 'sqlServer', groups: [] }, global: { plugins: [createPinia()] } })
  await wrapper.get('input').setValue('SQL Server')
  await wrapper.findAll('button').find(button => button.text() === '测试连接')!.trigger('click')
  const requestId = vi.mocked(desktop.test).mock.calls[0][1]
  await wrapper.findAll('button').find(button => button.text() === '停止测试')!.trigger('click')
  await flushPromises()
  expect(cancel).toHaveBeenCalledExactlyOnceWith(requestId)
  expect(wrapper.text()).toContain('操作已取消')
  wrapper.unmount()
})

it('keeps verification selected on a certificate error until SQL Server trust is explicitly chosen', async () => {
  const test = vi.spyOn(desktop, 'test')
    .mockRejectedValueOnce({ kind: 'untrustedCertificate', message: '0x800B0109' })
    .mockResolvedValueOnce(undefined)
  const wrapper = mount(ConnectionDialog, { props: { engine: 'sqlServer', groups: [] }, global: { plugins: [createPinia()] } })
  await wrapper.get('input').setValue('本地 SQL Server')
  const tls = wrapper.findAll('select')[1]
  const testButton = () => wrapper.findAll('button').find(button => button.text() === '测试连接')!
  await testButton().trigger('click')
  await flushPromises()
  expect((tls.element as HTMLSelectElement).value).toBe('verify')
  expect(test).toHaveBeenCalledTimes(1)
  expect(wrapper.text()).toContain('服务器证书不受信任')

  await tls.setValue('trustServerCertificate')
  expect(wrapper.text()).toContain('跳过证书和主机名校验')
  await testButton().trigger('click')
  await flushPromises()
  expect(test.mock.calls[1][0].config.tls).toBe('trustServerCertificate')
  expect(wrapper.text()).toContain('连接成功')
  wrapper.unmount()
})
