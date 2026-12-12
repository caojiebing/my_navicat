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
  vi.spyOn(desktop, 'loadLibrary').mockResolvedValue(null)
  vi.spyOn(desktop, 'saveLibrary').mockResolvedValue()
  vi.spyOn(desktop, 'open').mockResolvedValue()
  vi.spyOn(desktop, 'close').mockResolvedValue()
  vi.spyOn(desktop, 'tableInfo').mockResolvedValue([])
  vi.spyOn(desktop, 'catalog').mockImplementation(async (_id, request) => mockCatalog(request))
})

describe('workspace', () => {
  it('restores grouped queries, paused history and drafts without running SQL', async () => {
    const store = useWorkspace()
    await store.initialize()
    const item = { profileId: 'pg', database: 'pilot_lab', sql: 'SELECT 1' }
    store.openQuery(item)
    store.rememberQuery(item)
    store.savedQueries.push({ ...store.queryHistory[0], group: '开发', name: '检查' })
    store.recordHistory = false
    store.rememberQuery({ ...item, sql: 'SELECT 2' })
    await store.flushLibrary()
    vi.mocked(desktop.loadLibrary).mockResolvedValue(vi.mocked(desktop.saveLibrary).mock.calls[0][0])
    const run = vi.spyOn(desktop, 'query')
    setActivePinia(createPinia())
    const restored = useWorkspace()
    await restored.initialize()
    expect(restored.activeTab?.query).toEqual(item)
    expect(restored.savedQueries[0].group).toBe('开发')
    expect(restored.recordHistory).toBe(false)
    expect(restored.queryHistory).toHaveLength(1)
    expect(run).not.toHaveBeenCalled()
  })

  it('does not overwrite an unreadable library', async () => {
    vi.mocked(desktop.loadLibrary).mockResolvedValue('{')
    const store = useWorkspace()
    await store.initialize()
    store.openQuery({ profileId: 'pg', database: 'pilot_lab', sql: 'SELECT 1' })
    await store.flushLibrary()
    expect(store.libraryError).toContain('已暂停')
    expect(desktop.saveLibrary).not.toHaveBeenCalled()
  })

  it('preserves pinned tabs during batch close and restores their position', () => {
    const store = useWorkspace()
    for (const sql of ['a', 'b', 'c']) store.openQuery({ profileId: 'pg', database: 'pilot_lab', sql })
    const id = store.tabs[1].node.id
    store.togglePin(id)
    store.closeUnpinned(1, 2)
    expect(store.tabs.map(tab => tab.query?.sql)).toEqual(['b', 'c'])
    store.closeUnpinned()
    expect(store.active).toBe(id)
    store.closeTabs(() => true)
    store.reopen()
    expect(store.activeTab?.pinned).toBe(true)
  })

  it('searches loaded comments without accepting stale statistics after refresh', async () => {
    const store = useWorkspace()
    await store.initialize()
    await store.open(profile, null)
    const db = store.tree.find(row => row.node.level === 'database')!.node
    await store.load(db)
    const tables = store.categories(store.children(db)[0]).find(item => item.kind === 'table')!
    const info = { name: '连接验收', rows: '0', bytes: null, comment: '中文备注', created: null }
    let release!: () => void
    vi.mocked(desktop.tableInfo)
      .mockReturnValueOnce(new Promise(resolve => { release = () => resolve([{ ...info, rows: '15' }]) }))
      .mockResolvedValueOnce([info])
      .mockRejectedValueOnce({ kind: 'permission', message: '不可用' })
    await store.load(tables)
    await store.refresh(tables)
    expect(desktop.tableInfo).toHaveBeenCalledWith('pg', 'pilot_lab', 'public')
    release()
    await Promise.resolve()
    store.filter = '中文备注'
    expect(store.tree.at(-1)?.node.info?.rows).toBe('0')
    await store.refresh(tables)
    expect(store.infoErrors[tables.id]?.message).toBe('不可用')
    expect(store.children(tables)[0].label).toBe('连接验收')
  })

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

it('guards batch close, disconnect, profile removal and a pending write', async () => {
  const store = useWorkspace()
  store.openTab({ level: 'object', kind: 'table', id: 't', profileId: 'pg', label: 't' })
  store.activeTab!.pendingEdits = true
  store.openQuery({ profileId: 'pg', database: 'lab', sql: '' })
  store.closeUnpinned()
  expect(store.closing).toHaveLength(2)
  expect(store.tabs).toHaveLength(2)
  await expect(store.disconnect('pg')).rejects.toThrow('未提交')
  expect(desktop.close).not.toHaveBeenCalled()
  await expect(store.removeProfile('pg')).rejects.toThrow('未提交')
  store.tabs[0].savingEdits = true
  store.confirmClose()
  expect(store.tabs).toHaveLength(2)
  store.tabs[0].savingEdits = false
  store.confirmClose()
  expect(store.tabs).toHaveLength(0)
  store.reopen()
  expect(store.activeTab?.pendingEdits).toBeFalsy()
})

it('bounds successful timing samples by scope and respects paused and cleared history', () => {
  const store = useWorkspace()
  const target = { profileId:'pg', database:'a', sql:'SELECT 1' }
  const id = store.rememberQuery(target)!
  for (let ms=1; ms<=22; ms++) store.recordDuration(store.rememberQuery(target)!,ms)
  store.rememberQuery({...target,database:'b'})
  expect(store.queryHistory[0].timings).toEqual([])
  store.recordHistory = false
  store.recordDuration(id,100)
  expect(store.queryHistory[1].timings).toEqual(Array.from({length:20},(_,i) => 22-i))
  store.recordHistory = true
  store.queryHistory = []
  store.recordDuration(id,1)
  expect(store.queryHistory).toEqual([])
})

it('reorders complete profile groups and searches by host', async()=>{
  const store=useWorkspace()
  const profiles=['a','b','a'].map((group,i)=>({...profile,id:String(i),group,host:'host'+i}))
  vi.mocked(desktop.load).mockResolvedValue({profiles,settings:{theme:'light',sidebarWidth:240},portable:false,onlineIds:[]})
  const reorder=vi.spyOn(desktop,'reorder').mockResolvedValue([profiles[1],profiles[0],profiles[2]])
  await store.initialize()
  await store.moveGroup('a','b')
  expect(reorder).toHaveBeenCalledWith(['1','0','2'],'0','a')
  store.filter='host2'
  expect(store.tree.filter(t=>t.node.level==='connection').map(t=>t.node.profileId)).toEqual(['2'])
})

it('restores split direction, ratio, editor settings, groups and task mapping',async()=>{
  const store=useWorkspace()
  await store.initialize()
  for (const sql of ['SELECT 1','SELECT 2']) store.openQuery({profileId:'pg',database:'db',sql})
  store.tabs[1].group='报表'
  store.split=store.tabs[1].node.id
  Object.assign(store.preferences,{vertical:true,ratio:65,shortcut:'F8',indent:4,mappings:{x:{columns:['a'],emptyNull:true}}})
  await store.flushLibrary()
  vi.mocked(desktop.loadLibrary).mockResolvedValue(vi.mocked(desktop.saveLibrary).mock.calls[0][0])
  setActivePinia(createPinia())
  const restored=useWorkspace()
  await restored.initialize()
  expect(restored.preferences).toEqual(store.preferences)
  expect(restored.tabs[1].group).toBe('报表')
  expect(restored.split).toBe(restored.tabs[1].node.id)
})

it('keeps query copies separate from the main library',async()=>{
  const store=useWorkspace()
  await store.initialize(true)
  store.openQuery({profileId:'pg',database:'db',sql:'SELECT 2'})
  await store.flushLibrary()
  expect(desktop.loadLibrary).not.toHaveBeenCalled()
  expect(desktop.saveLibrary).not.toHaveBeenCalled()
})
