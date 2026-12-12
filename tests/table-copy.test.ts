import { createPinia, setActivePinia } from 'pinia'
import { expect, it, vi } from 'vitest'
import { newDraft, type CatalogNode, type Engine } from '../src/model'
import { useWorkspace } from '../src/workspace'

function setup(engine: Engine) {
  setActivePinia(createPinia())
  const store = useWorkspace()
  store.profiles = [engine, engine, 'postgres', engine === 'mysql' ? 'sqlServer' : 'mysql'].map((kind, i) => ({
    ...newDraft(kind as Engine).config, id: String(i), name: String(i), hasPassword: false,
  }))
  for (const profile of store.profiles) store.states[profile.id] = 'online'
  const source: CatalogNode = { id: 'a', level: 'object', label: 'a', kind: 'table', parentId: 'tables',
    database: 'db', profileId: '0', schema: engine === 'mysql' ? undefined : 'dbo' }
  const target: CatalogNode = { id: 't', level: 'database', label: 'db', database: 'db', profileId: '1' }
  const event = { dataTransfer: { setData: vi.fn() }, preventDefault: vi.fn() } as unknown as DragEvent
  return { store, source, target, event }
}

it.each(['mysql', 'sqlServer'] as const)('limits %s drops to other online databases of the same engine', engine => {
  const { store, source, target, event } = setup(engine)
  store.dragTables(event, source, [source, { ...source, id: 'b', label: 'b' }])
  expect(store.draggedTables.map(t => t.label)).toEqual(['a', 'b'])
  expect(event.dataTransfer?.effectAllowed).toBe('copy')
  expect(store.canDropTables(target)).toBe(true)
  expect(store.canDropTables({ ...target, level: 'category', kind: 'table' })).toBe(true)
  expect(store.canDropTables({ ...target, level: 'category', kind: 'view' })).toBe(false)
  expect(store.canDropTables({ ...target, profileId: '0', database: 'other' })).toBe(true)
  for (const profileId of ['0', '2', '3']) expect(store.canDropTables({ ...target, profileId })).toBe(false)
  store.states['1'] = 'offline'
  expect(store.canDropTables(target)).toBe(false)
})

it('rejects mixed selections and only drags an unselected table by itself', () => {
  const { store, source, event } = setup('mysql')
  store.dragTables(event, source, [source, { ...source, id: 'b', parentId: 'other' }])
  expect(event.preventDefault).toHaveBeenCalled()
  expect(store.draggedTables).toEqual([])
  store.dragTables(event, source, [{ ...source, id: 'b' }])
  expect(store.draggedTables).toEqual([source])
  expect(store.draggableTable({ ...source, profileId: '2' })).toBe(false)
  expect(store.draggableTable({ ...source, kind: 'view' })).toBe(false)
})
