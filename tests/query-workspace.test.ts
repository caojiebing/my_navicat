import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { reactive } from 'vue'
import { afterEach, expect, it, vi } from 'vitest'
import QueryWorkspace from '../src/components/QueryWorkspace.vue'
import { desktop } from '../src/desktop'
import { newDraft } from '../src/model'
import { useWorkspace } from '../src/workspace'

vi.mock('../src/monaco', () => { throw new Error('Use fallback editor in jsdom') })
afterEach(() => vi.restoreAllMocks())

it('runs the entire script without a selection and sends only selected SQL to the newly chosen database', async () => {
  const pinia = createPinia()
  setActivePinia(pinia)
  const store = useWorkspace()
  store.profiles = [{ ...newDraft('sqlServer').config, id: 'server', name: '测试', hasPassword: false }]
  store.states.server = 'online'
  vi.spyOn(desktop, 'catalog').mockResolvedValue(['alpha', 'beta'])
  const query = vi.spyOn(desktop, 'query').mockResolvedValue({
    sets: ['a;b', '2'].map(value => ({ columns: ['result'], rows: [[value]], truncated: false })),
    affectedRows: 0, elapsedMs: 2, omitted: false, error: null,
  })
  const state = reactive({ profileId: 'server', database: 'alpha', sql: '' })
  const wrapper = mount(QueryWorkspace, { props: { state, active: true, theme: 'light' }, global: { plugins: [pinia] } })
  await vi.waitFor(() => expect(wrapper.find('textarea').exists()).toBe(true))
  const input = wrapper.get<HTMLTextAreaElement>('textarea')
  const text = "SELECT 'a;b';\nSELECT 2;"
  await input.setValue(text)
  const run = (label: string) => wrapper.findAll('button').find(button => button.text() === label)!
  await run('执行全部').trigger('click')
  await flushPromises()
  expect(query).toHaveBeenNthCalledWith(1, 'server', expect.any(String), 'alpha', text)

  const cell = wrapper.get('.query-results tbody td')
  expect(cell.text()).toBe('a;b')
  await cell.trigger('mousedown', { button: 0 })
  expect(cell.classes()).toContain('marked')
  await run('结果 2').trigger('click')
  expect(wrapper.get('.query-results tbody td').text()).toBe('2')
  expect(wrapper.find('td.marked').exists()).toBe(false)
  await wrapper.get('select[aria-label="查询数据库"]').setValue('beta')
  input.element.setSelectionRange(text.indexOf('SELECT 2'), text.length)
  await input.trigger('select')
  await run('执行选中').trigger('click')
  await flushPromises()
  expect(query).toHaveBeenNthCalledWith(2, 'server', expect.any(String), 'beta', 'SELECT 2;')
  wrapper.unmount()
})

it('requests an offline connection on selection and loads its databases when it comes online', async () => {
  const pinia = createPinia()
  setActivePinia(pinia)
  const store = useWorkspace()
  const online = { ...newDraft('postgres').config, id: 'online', name: '已连接', hasPassword: true }
  const offline = { ...newDraft('mysql').config, id: 'offline', name: '未连接', database: 'sample', hasPassword: true }
  store.profiles = [online, offline]
  store.states.online = 'online'
  const catalog = vi.spyOn(desktop, 'catalog').mockImplementation(async id => id === 'online' ? ['postgres'] : ['sample', 'other'])
  const connect = vi.fn(() => { store.states.offline = 'connecting' })
  const state = reactive({ profileId: 'online', database: 'postgres', sql: 'SELECT 1;' })
  const wrapper = mount(QueryWorkspace, {
    props: { state, active: true, theme: 'light', onConnect: connect }, global: { plugins: [pinia] },
  })
  const connection = wrapper.get('select[aria-label="查询连接"]')
  const databases = wrapper.get<HTMLSelectElement>('select[aria-label="查询数据库"]')
  await flushPromises()

  await connection.setValue('offline')
  expect(connect).toHaveBeenCalledExactlyOnceWith(offline)
  expect(state.database).toBe('')
  expect(databases.element.disabled).toBe(true)
  expect(databases.text()).toContain('正在连接')
  expect(catalog).not.toHaveBeenCalledWith('offline', { level: 'databases' })

  store.states.offline = 'online'
  await flushPromises()
  expect(catalog).toHaveBeenCalledWith('offline', { level: 'databases' })
  expect(databases.element.disabled).toBe(false)
  expect(databases.element.value).toBe('sample')
  expect(Array.from(databases.element.options, option => option.value)).toEqual(['', 'sample', 'other'])
  expect(state.sql).toBe('SELECT 1;')

  await connection.setValue('online')
  await flushPromises()
  expect(connect).toHaveBeenCalledTimes(1)
  expect(databases.element.value).toBe('postgres')
  wrapper.unmount()
})
