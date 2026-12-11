import { createPinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { desktop } from '../src/desktop'
import { newDraft, type CatalogRequest, type Profile } from '../src/model'
import { useWorkspace } from '../src/workspace'

const draft = newDraft('postgres')
const profile: Profile = { ...draft.config, id: 'pg', name: '研发数据库', hasPassword: true }

function mockCatalog(request: CatalogRequest) {
  switch (request.level) {
    case 'databases': return ['pilot_lab']
    case 'schemas': return ['public']
    case 'objects': return ['连接验收']
  }
}

beforeEach(() => {
  vi.restoreAllMocks()
  setActivePinia(createPinia())
  vi.spyOn(desktop, 'available').mockReturnValue(true)
  vi.spyOn(desktop, 'load').mockResolvedValue({
    profiles: [profile], settings: { theme: 'system', sidebarWidth: 264 }, portable: false, onlineIds: [],
  })
  vi.spyOn(desktop, 'open').mockResolvedValue()
  vi.spyOn(desktop, 'close').mockResolvedValue()
  vi.spyOn(desktop, 'catalog').mockImplementation(async (_id, request) => mockCatalog(request))
})

describe('workspace', () => {
  it('fetches only the expanded database scope and opens its object list', async () => {
    const store = useWorkspace()
    await store.initialize()
    expect(desktop.catalog).not.toHaveBeenCalled()
    await store.open(profile, null)
    expect(desktop.catalog).toHaveBeenCalledExactlyOnceWith('pg', { level: 'databases' })
    const database = store.tree.find(row => row.node.level === 'database')!.node
    await store.setExpanded(database, true)
    expect(desktop.catalog).toHaveBeenLastCalledWith('pg', { level: 'schemas', database: 'pilot_lab' })
    const schema = store.children(database)[0]
    await store.setExpanded(schema, true)
    const tables = store.children(schema).find(node => node.kind === 'table')!
    await store.setExpanded(tables, true)
    expect(desktop.catalog).toHaveBeenLastCalledWith('pg', {
      level: 'objects', database: 'pilot_lab', schema: 'public', kind: 'table',
    })
    expect(store.children(tables).map(node => node.label)).toEqual(['连接验收'])

    store.openTab(tables)
    store.closeTabs(tab => tab.node.id === tables.id)
    expect(store.activeTab).toBeUndefined()
    store.reopen()
    expect(store.activeTab?.node.id).toBe(tables.id)
  })

  it('discards a catalog response that arrives after disconnect', async () => {
    const store = useWorkspace()
    await store.initialize()
    let send: (names: string[]) => void = () => {}
    vi.mocked(desktop.catalog).mockReturnValueOnce(new Promise(resolve => { send = resolve }))
    const opening = store.open(profile, null)
    await vi.waitFor(() => expect(desktop.catalog).toHaveBeenCalled())
    await store.disconnect(profile.id)
    send(['discard'])
    await opening
    expect(store.onlineCount).toBe(0)
    expect(store.children(store.connection(profile))).toEqual([])
    expect(store.tree.some(row => row.node.label === 'discard')).toBe(false)
  })
})
