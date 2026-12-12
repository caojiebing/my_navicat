import { columnTypes, quoteIdentifier } from './table-design'
import type { Engine } from './model'

export type Rows = (string | null)[][]
export const tableKey = (schema: string | null, name: string | null) => JSON.stringify([schema,name])
export const tableName = (schema: string | null, name: string | null) => [schema,name].filter(Boolean).join('.')

export function schemaDiff(source: Rows, target: Rows, engine: Engine, database: string) {
  const key = (row: Rows[number]) => JSON.stringify(row.slice(0,3))
  const left = new Map(source.map(row => [key(row),row]))
  const right = new Map(target.map(row => [key(row),row]))
  const tables = new Set(target.map(row => tableKey(row[0],row[1])))
  const rows: string[][] = [], sql: string[] = []
  const describe = (r?: Rows[number]) => r ? [r[3], r[4] === 'YES' ? 'NULL' : 'NOT NULL',
    r[5] == null ? '' : 'DEFAULT ' + r[5],r[6]].filter(Boolean).join(' ') : '—'
  const quote = (name: string) => quoteIdentifier(engine,name)
  for (const id of new Set([...left.keys(),...right.keys()])) {
    const a = left.get(id), b = right.get(id)
    if (a && b && JSON.stringify(a) === JSON.stringify(b)) continue
    const [schema,name,col,type,nullable,def,extra] = (a ?? b)!
    const ns = engine === 'mysql' ? database : schema
    let action = !a ? '仅目标存在' : b ? '定义不同' : '人工复核'
    if (a && !b && !tables.has(tableKey(schema,name))) action = '缺少目标表'
    else if (a && !b && ns && name && col && type && nullable === 'YES' && def == null && !extra &&
      ![ns,name,col].some(s => /[\x00-\x1f]/.test(s)) && supported(engine,type)) {
      action = '新增字段'
      sql.push('ALTER TABLE ' + quote(ns) + '.' + quote(name) + ' ADD ' + quote(col) + ' ' + type + ' NULL;')
    }
    rows.push([tableName(schema,name),col ?? '',describe(a),describe(b),action])
  }
  return {rows,sql:sql.join('\n')}
}

function supported(engine: Engine, type: string) {
  const value = type.toLowerCase()
  if (columnTypes[engine].includes(value)) return true
  if (engine === 'postgres' && /^(character varying|character)\(\d+\)$/.test(value)) return true
  const base = value.split('(')[0]
  if (!columnTypes[engine].some(t => t.startsWith(base + '('))) return false
  return ['numeric','decimal'].includes(base) ? /^\w+\(\d+,\s?\d+\)$/.test(value) : /^\w+\(\d+\)$/.test(value)
}

export function diagram(columns: Rows, links: Rows, search: string) {
  const tables = new Map<string,{ id:string; label:string; fields:string[] }>()
  for (const [schema,name,col] of columns) {
    const id = tableKey(schema,name)
    if (!tables.has(id)) tables.set(id,{ id,label:tableName(schema,name),fields:[] })
    if (col) tables.get(id)!.fields.push(col)
  }
  const edges = links.map(([s,t,c,rs,rt,rc,key]) => ({
    from:tableKey(s,t),to:tableKey(rs,rt),field:c,ref:rc,key,
  })).filter(e => tables.has(e.from) && tables.has(e.to))
  const match = search.trim().toLowerCase()
  const ids = new Set([...tables.values()].filter(t => t.label.toLowerCase().includes(match)).map(t => t.id))
  const adjacent = edges.filter(e => ids.has(e.from) || ids.has(e.to))
  const visible = new Set([...ids,...adjacent.flatMap(e => [e.from,e.to])])
  const counts = new Map<string,number>()
  for (const e of adjacent) for (const id of [e.from,e.to]) counts.set(id,(counts.get(id) ?? 0)+1)
  const nodes = [...visible].sort((a,b) => Number(ids.has(b))-Number(ids.has(a)) || (counts.get(b) ?? 0)-(counts.get(a) ?? 0))
    .slice(0,60).map(id => tables.get(id)!)
  const shown = new Set(nodes.map(n => n.id))
  return { nodes, total:visible.size, edges:adjacent.filter(e => shown.has(e.from) && shown.has(e.to)) }
}

export interface SchemaKeys { keys:Rows; links:Rows; checks:Rows }
function definitions(data:SchemaKeys) {
  const groups = new Map<string,Rows>()
  function add(row:Rows[number]) {
    const id = JSON.stringify(row.slice(0,4))
    if (!groups.has(id)) groups.set(id,[])
    groups.get(id)!.push(row)
  }
  for (const row of data.keys) add(row)
  for (const [s,t,c,rs,rt,rc,key,del,update] of data.links) add([s,t,key,'FOREIGN KEY',c,rs,rt,rc,del,update])
  for (const [s,t,key,expr] of data.checks) add([s,t,key,'CHECK',expr])
  return groups
}

function rule(value:string|null) {
  const codes:Record<string,string> = { a:'NO ACTION',r:'RESTRICT',c:'CASCADE',n:'SET NULL',d:'SET DEFAULT' }
  const name = value?.replaceAll('_',' ') ?? ''
  return ['NO ACTION','RESTRICT','CASCADE','SET NULL','SET DEFAULT'].includes(name) ? name :
    Object.hasOwn(codes,name) ? codes[name] : ''
}

export function keyDiff(source:SchemaKeys,target:SchemaKeys,columns:Rows,engine:Engine,database:string) {
  const left = definitions(source), right = definitions(target)
  const rows:string[][] = [], sql:string[] = []
  const available = new Set(columns.map(r => JSON.stringify(r.slice(0,3))))
  const has = (...parts:(string|null)[]) => available.has(JSON.stringify(parts))
  const quote = (s:string) => quoteIdentifier(engine,s)
  const table = (s:string|null,t:string) => quote(engine==='mysql' ? database : s!) + '.' + quote(t)
  const existing = new Set([...right.values()].map(([r]) => JSON.stringify(r.slice(0,3))))
  const primary = new Set(target.keys.filter(r => r[3]==='PRIMARY KEY').map(r => tableKey(r[0],r[1])))
  const describe = (g?:Rows) => g?.map(r => r.slice(4).filter(Boolean).join(' ')).join(', ') || '—'
  for (const id of new Set([...left.keys(),...right.keys()])) {
    const a = left.get(id), b = right.get(id)
    if (a && b && JSON.stringify(a) === JSON.stringify(b)) continue
    const [s,t,name,kind] = (a ?? b)![0]
    let statement = ''
    if (a && !b && t && name && (engine==='mysql'||s) && !existing.has(JSON.stringify(a[0].slice(0,3))) &&
        a.every(r => r[4] && has(s,t,r[4]) && !r.some(v=>v && /[\x00-\x1f]/.test(v)))) {
      const dest = table(s,t)
      const alter = 'ALTER TABLE '+dest+' ADD CONSTRAINT '+quote(name)+' '
      if (kind === 'FOREIGN KEY') {
        const [,,,,,rs,rt,,del,update] = a[0]
        if (rt && (engine==='mysql'||rs) && rule(del) && rule(update) && a.every(r => r[5]===rs && r[6]===rt && r[7] && has(rs,rt,r[7]))) {
          statement = alter+'FOREIGN KEY ('+a.map(r=>quote(r[4]!)).join(', ')+') REFERENCES '+table(rs,rt)+
            ' ('+a.map(r=>quote(r[7]!)).join(', ')+') ON DELETE '+rule(del)+' ON UPDATE '+rule(update)+';'
        }
      } else if (a.every(r => r[5]==='ASC'||r[5]==='DESC')) {
        const keys = '('+a.map(r=>quote(r[4]!)+(r[5]==='DESC'?' DESC':'')).join(', ')+')'
        if (kind==='INDEX' || kind==='UNIQUE INDEX') statement = 'CREATE '+kind+' '+quote(name)+' ON '+dest+' '+keys+';'
        if (kind==='UNIQUE') statement = alter+'UNIQUE '+keys+';'
        if (kind==='PRIMARY KEY' && !primary.has(tableKey(s,t))) statement = (engine==='mysql'?'ALTER TABLE '+dest+' ADD ':alter)+'PRIMARY KEY '+keys+';'
      }
    }
    if (statement) sql.push(statement)
    rows.push([tableName(s,t),kind+' · '+name,describe(a),describe(b),statement?'可新增':b && !a?'仅目标存在':'人工复核'])
  }
  return {rows,sql:sql.join('\n')}
}
