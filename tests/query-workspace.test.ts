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
  const query = vi.spyOn(desktop, 'query').mockResolvedValue({ sets: [], affectedRows: 0, elapsedMs: 2, omitted: false, error: null })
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

  await wrapper.get('select[aria-label="查询数据库"]').setValue('beta')
  input.element.setSelectionRange(text.indexOf('SELECT 2'), text.length)
  await input.trigger('select')
  await run('执行选中').trigger('click')
  await flushPromises()
  expect(query).toHaveBeenNthCalledWith(2, 'server', expect.any(String), 'beta', 'SELECT 2;')
  wrapper.unmount()
})
