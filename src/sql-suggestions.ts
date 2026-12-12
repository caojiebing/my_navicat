import { desktop } from './desktop'
import type { Engine, QueryObject, Relation } from './model'
import { quoteSqlName, type Source, type SqlName, type sqlContext } from './sql-context'

type Context = NonNullable<ReturnType<typeof sqlContext>>

export interface QueryScope {
  engine: Engine
  profileId: string
  database: string
  databases: string[]
}

type Kind = 'template' | 'keyword' | 'function' | 'table' | 'view' | 'schema' | 'database' | 'field'

interface Suggestion {
  label: string
  match: string
  detail: string
  insert: string
  kind: Kind
  follow?: boolean
}

const keywords = ('SELECT FROM WHERE AS DISTINCT JOIN LEFT RIGHT INNER OUTER ON AND OR NOT NULL IS IN BETWEEN LIKE ' +
  'GROUP BY HAVING ORDER ASC DESC UNION ALL EXISTS CASE WHEN THEN ELSE END WITH CAST CREATE ALTER TABLE VIEW ' +
  'INSERT INTO VALUES UPDATE SET DELETE DATABASE').split(' ')
const functions = ['COUNT', 'SUM', 'AVG', 'MIN', 'MAX', 'COALESCE', 'NULLIF', 'LOWER', 'UPPER', 'ROUND', 'ABS', 'CAST', 'ROW_NUMBER', 'DENSE_RANK', 'RANK', 'LAG', 'LEAD']
const dialect = {
  mysql: { keywords: ['USE', 'LIMIT', 'OFFSET', 'SHOW', 'DESCRIBE'], functions: ['IFNULL', 'NOW', 'CONCAT', 'DATE_FORMAT', 'GROUP_CONCAT', 'JSON_EXTRACT'] },
  postgres: { keywords: ['LIMIT', 'OFFSET', 'ILIKE', 'RETURNING'], functions: ['NOW', 'CONCAT', 'DATE_TRUNC', 'STRING_AGG', 'TO_CHAR', 'JSONB_AGG'] },
  sqlServer: { keywords: ['USE', 'TOP', 'OFFSET', 'FETCH', 'GO'], functions: ['ISNULL', 'GETDATE', 'DATEADD', 'DATEDIFF', 'STRING_AGG', 'TRY_CONVERT'] },
}

function item(kind: Kind, name: string, insert: string, detail: string, follow = false): Suggestion {
  return { kind, label: name, match: name, insert, detail, follow }
}

function sqlTemplates(engine: Engine): Suggestion[] {
  const preview = engine === 'sqlServer'
    ? 'SELECT TOP (\${1:1000}) *\nFROM \${2:表名};'
    : 'SELECT *\nFROM \${1:表名}\nLIMIT \${2:1000};'
  return [
    ['SELECT', '查询数据', 'SELECT \${1:*}\nFROM \${2:表名};'],
    ['SELECT WHERE', '按条件查询', 'SELECT \${1:*}\nFROM \${2:表名}\nWHERE \${3:条件};'],
    ['SELECT TOP/LIMIT', '预览前 N 行', preview],
    ['SELECT COUNT', '统计记录数', 'SELECT COUNT(*)\nFROM \${1:表名};'],
    ['SELECT GROUP BY', '分组统计', 'SELECT ${1:字段}, COUNT(*) AS total\nFROM ${2:表名}\nGROUP BY ${1:字段};'],
    ['WITH', '公共表表达式', 'WITH ${1:cte} AS (\n  SELECT * FROM ${2:表名}\n)\nSELECT * FROM ${1:cte};'],
    ['SELECT JOIN', '关联两张表', 'SELECT \${1:a.*}\nFROM \${2:主表} AS a\nJOIN \${3:关联表} AS b ON \${4:a.id = b.id};'],
  ].map(([match, detail, insert]) => ({ ...item('template', match + ' · ' + detail, insert, '查询模板'), match }))
}

function cache<T>() {
  const entries = new Map<string, { until: number; value: Promise<T[]> }>()
  return {
    clear: () => entries.clear(),
    get(key: string, load: () => Promise<T[]>) {
      const found = entries.get(key)
      if (found && found.until > Date.now()) return found.value
      if (entries.size >= 64) entries.delete(entries.keys().next().value!)
      const entry = { until: Date.now() + 45_000, value: load().catch(() => {
        entry.until = Date.now() + 5_000
        return []
      }) }
      entries.set(key, entry)
      return entry.value
    },
  }
}

function sameName(engine: Engine, typed: SqlName, name: string) {
  if (typed.quoted || engine === 'mysql') return typed.value === name
  if (engine === 'postgres') return typed.value.toLowerCase() === name
  return typed.value.toLowerCase() === name.toLowerCase()
}

function sourceName(engine: Engine, token: SqlName) {
  return engine === 'postgres' && !token.quoted ? token.value.toLowerCase() : token.value
}

export function createSqlSuggestions() {
  const objectCache = cache<QueryObject>()
  const columnCache = cache<string>()
  function objects(scope: QueryScope, database: string) {
    if (!scope.profileId || !database) return Promise.resolve([])
    const key = JSON.stringify([scope.profileId, database])
    return objectCache.get(key, () => desktop.queryObjects(scope.profileId, database))
  }
  function columns(scope: QueryScope, target: Relation) {
    return columnCache.get(JSON.stringify([scope.profileId, target.database, target.schema, target.name]),
      () => desktop.queryColumns(scope.profileId, target))
  }

  function dbName(scope: QueryScope, name: SqlName) {
    return scope.databases.find(database => database === name.value) ??
      scope.databases.find(database => sameName(scope.engine, name, database))
  }

  async function resolveSource(scope: QueryScope, source: Source): Promise<Relation | undefined> {
    const name = source.path.at(-1)!
    const prefix = source.path.slice(0, -1)
    const engine = scope.engine
    if (prefix.length > (engine === 'sqlServer' ? 2 : 1)) return
    const crossDatabase = prefix.length > 0 && (engine === 'mysql' || prefix.length === 2)
    const database = crossDatabase ? dbName(scope, prefix[0]) : scope.database
    if (!database) return
    const schema = engine === 'mysql' ? undefined : prefix.at(-1)
    const candidates = (await objects(scope, database)).filter(object => sameName(engine, name, object.name))
    const object = schema?.value
      ? candidates.find(candidate => !!candidate.schema && sameName(engine, schema, candidate.schema))
      : candidates.filter(candidate => candidate.priority > 0).sort((a, b) => a.priority - b.priority)[0]
    if (object) return { database, schema: object.schema, name: object.name }
  }

  function namespaces(scope: QueryScope, list: QueryObject[]) {
    const schemas = [...new Set(list.flatMap(object => object.schema ? [object.schema] : []))]
    return schemas.map(name => item('schema', name, quoteSqlName(scope.engine, name) + '.', '架构', true))
  }

  function databaseNames(scope: QueryScope, prefix = false) {
    return scope.databases.map(name => item('database', name, quoteSqlName(scope.engine, name) + (prefix ? '.' : ''), '数据库', prefix))
  }

  function relationNames(scope: QueryScope, list: QueryObject[], includeSchema: boolean) {
    return list.map(object => {
      const name = quoteSqlName(scope.engine, object.name)
      const insert = includeSchema && object.schema ? quoteSqlName(scope.engine, object.schema) + '.' + name : name
      const kind = object.view ? 'view' : 'table'
      return item(kind, object.name, insert, (object.view ? '视图' : '表') + (object.schema ? ' · ' + object.schema : ''))
    })
  }

  async function relations(scope: QueryScope, qualifier: SqlName[]) {
    const engine = scope.engine
    if (!qualifier.length) {
      const list = await objects(scope, scope.database)
      return [...relationNames(scope, list, true), ...namespaces(scope, list),
        ...(engine === 'postgres' ? [] : databaseNames(scope, true))]
    }
    const [first, second] = qualifier
    if (engine === 'mysql' && qualifier.length === 1) {
      const name = dbName(scope, first)
      return name ? relationNames(scope, await objects(scope, name), false) : []
    }
    if (engine === 'sqlServer' && qualifier.length === 2) {
      const name = dbName(scope, first)
      if (!name) return []
      const list = await objects(scope, name)
      const scoped = list.filter(object => second.value
        ? !!object.schema && sameName(engine, second, object.schema) : object.priority > 0)
      return relationNames(scope, scoped.sort((a, b) => a.priority - b.priority), false)
    }
    if (qualifier.length !== 1) return []
    const local = (await objects(scope, scope.database)).filter(object =>
      !!object.schema && sameName(engine, first, object.schema))
    const cross = engine === 'sqlServer' ? dbName(scope, first) : undefined
    return [...relationNames(scope, local, false), ...(cross ? namespaces(scope, await objects(scope, cross)) : [])]
  }

  async function fields(scope: QueryScope, context: Context, active: () => boolean) {
    const qualified = context.qualifier.length > 0
    const q = context.qualifier
    let refs = context.sources
    if (qualified) {
      refs = refs.filter(source => {
        if (q.length === 1) return sameName(scope.engine, q[0], sourceName(scope.engine, source.alias ?? source.path.at(-1)!))
        return !source.alias && q.length === source.path.length &&
          source.path.every((part, index) => sameName(scope.engine, q[index], sourceName(scope.engine, part)))
      })
      if (!refs.length && !context.sources.length) refs = [{ path: q }]
    }
    const resolved = await Promise.all(refs.slice(0, 8).map(async source => {
      const target = await resolveSource(scope, source)
      if (!target || !active()) return
      return { source, target, names: await columns(scope, target) }
    }))
    const byName = new Map<string, number>()
    for (const entry of resolved) for (const name of entry?.names ?? []) {
      const key = scope.engine === 'sqlServer' ? name.toLowerCase() : name
      byName.set(key, (byName.get(key) ?? 0) + 1)
    }
    return resolved.flatMap(entry => {
      if (!entry) return []
      return entry.names.map(name => {
        const quote = (value: string) => quoteSqlName(scope.engine, value)
        const nameInQuery = entry.source.alias ? sourceName(scope.engine, entry.source.alias) : entry.target.name
        const key = scope.engine === 'sqlServer' ? name.toLowerCase() : name
        const ambiguous = !qualified && (byName.get(key) ?? 0) > 1
        const label = ambiguous ? nameInQuery + '.' + name : name
        return { ...item('field', label, (ambiguous ? quote(nameInQuery) + '.' : '') + quote(name), '字段 · ' + entry.target.name), match: name }
      })
    })
  }

  return {
    clear() { objectCache.clear(); columnCache.clear() },
    preload(scope: QueryScope) { void objects(scope, scope.database) },
    async complete(context: Context, scope: QueryScope, active: () => boolean): Promise<Suggestion[]> {
      if (context.mode === 'database') return databaseNames(scope)
      if (context.mode === 'relation') return relations(scope, context.qualifier)
      const fieldItems = await fields(scope, context, active)
      if (context.qualifier.length) return fieldItems.length ? fieldItems : relations(scope, context.qualifier)
      return [
        ...fieldItems,
        ...(!context.quote ? [...keywords, ...dialect[scope.engine].keywords].map(name => item('keyword', name, name, 'SQL 关键字')) : []),
        ...(!context.quote ? [...functions, ...dialect[scope.engine].functions].map(name =>
          item('function', name, name + (['NOW', 'GETDATE'].includes(name) ? '()'
            : ['ROW_NUMBER', 'RANK', 'DENSE_RANK'].includes(name) ? '() OVER (ORDER BY \${1:字段})'
              : name === 'CAST' ? '(${1:表达式} AS ${2:类型})' : '(${1:表达式})'), 'SQL 函数')) : []),
        ...(context.empty && !context.quote ? sqlTemplates(scope.engine) : []),
        ...(context.empty ? databaseNames(scope) : []),
      ]
    },
  }
}
