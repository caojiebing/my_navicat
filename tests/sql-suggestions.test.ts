import { afterEach, expect, it, vi } from 'vitest'
import { desktop } from '../src/desktop'
import type { Engine } from '../src/model'
import { sqlContext } from '../src/sql-context'
import { createSqlSuggestions } from '../src/sql-suggestions'

afterEach(() => vi.restoreAllMocks())

function atCursor(text: string, engine: Engine = 'sqlServer') {
  const position = text.indexOf('|')
  return sqlContext(text.replace('|', ''), position, engine)
}

it('finds qualified names and visible sources around the cursor without using earlier batches', () => {
  const context = atCursor('SELECT * FROM old\nGO\nSELECT T.na|me FROM [dbo].[人员] AS T JOIN audit AS a ON T.id = a.id')
  expect(context?.typed).toBe('na')
  expect(context?.end! - context?.start!).toBe(4)
  expect(context?.qualifier[0].value).toBe('T')
  expect(context?.sources.map(source => [source.path.map(part => part.value), source.alias?.value])).toEqual([
    [['dbo', '人员'], 'T'], [['audit'], 'a'],
  ])
  expect(atCursor('SELECT * FROM [库]..|')?.qualifier.map(part => part.value)).toEqual(['库', ''])
  expect(atCursor('SELECT * FROM [dbo].[人|员]')?.mode).toBe('relation')
  expect(atCursor('SELECT * FROM dbo.t AS x, |')?.mode).toBe('relation')
  expect(atCursor('SELECT COUNT(c|) FROM public.items', 'postgres')?.sources[0].path[1].value).toBe('items')
  expect(atCursor("SELECT 'from fake |")).toBeUndefined()
  expect(atCursor('SELECT $$FROM fake |$$', 'postgres')).toBeUndefined()
  expect(atCursor('SELECT -- FROM fake |')).toBeUndefined()
})

it('uses aliases to complete visible fields and switches metadata by connection and database', async () => {
  const objects = vi.spyOn(desktop, 'queryObjects').mockImplementation(async (_id, db) =>
    db === 'main' ? [{ schema: 'public', name: 'people', view: false, priority: 1 }]
      : [{ schema: 'private', name: 'accounting', view: true, priority: 0 }])
  const columns = vi.spyOn(desktop, 'queryColumns').mockResolvedValue(['id', '全名'])
  const source = createSqlSuggestions()
  const scope = { engine: 'postgres' as const, profileId: 'pg', database: 'main', databases: ['main', 'payroll'] }
  const context = atCursor('SELECT P.| FROM public.people AS P', 'postgres')!
  expect((await source.complete(context, scope, () => true)).map(item => item.insert)).toEqual(['"id"', '"全名"'])
  await source.complete(context, scope, () => true)
  expect(columns).toHaveBeenCalledExactlyOnceWith('pg', { database: 'main', schema: 'public', name: 'people' })
  const relation = atCursor('SELECT * FROM |', 'postgres')!
  const other = await source.complete(relation, { ...scope, database: 'payroll' }, () => true)
  expect(other.map(item => item.insert)).toEqual(['"private"."accounting"', '"private".'])
  expect(objects.mock.calls).toEqual([['pg', 'main'], ['pg', 'payroll']])
})

it('completes database-qualified objects and supplies dialect-appropriate templates offline', async () => {
  vi.spyOn(desktop, 'queryObjects').mockResolvedValue([{ schema: 'dbo', name: 'A]B', view: false, priority: 1 }])
  const source = createSqlSuggestions()
  const scope = { engine: 'sqlServer' as const, profileId: 'sql', database: 'main', databases: ['main', '归档'] }
  const names = await source.complete(atCursor('USE |')!, scope, () => true)
  expect(names.map(item => item.insert)).toEqual(['[main]', '[归档]'])
  const table = await source.complete(atCursor('SELECT * FROM [归档]..|')!, scope, () => true)
  expect(table.map(item => item.insert)).toEqual(['[A]]B]'])
  for (const engine of ['mysql', 'postgres', 'sqlServer'] as const) {
    const items = await source.complete(atCursor('sel|', engine)!, { ...scope, engine, profileId: '', databases: [] }, () => true)
    expect(items[0]).toMatchObject({ kind: 'keyword', label: 'SELECT' })
    expect(items.findIndex(item => item.kind === 'template')).toBeGreaterThan(0)
    const preview = items.find(item => item.label.includes('预览前'))!
    expect(preview.insert).toContain(engine === 'sqlServer' ? 'TOP (' : 'LIMIT ')
    expect(preview.insert).toContain('$' + '{1:')
  }
})
