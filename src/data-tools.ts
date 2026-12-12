import type { Field, Relation, RowEdit, TablePage } from './model'

export type Scope = { id: string; table: Relation }
export type Source = { columns: string[]; rows: (string | null)[][] }

export const batchSize = 1000
const maxRows = 100_000
const maxCells = 2_000_000
const maxChars = 32 * 1024 * 1024
type Progress = (rows: number) => void

function checkSize(rows: number, columns: number, chars: number) {
  if (rows > maxRows || rows * columns > maxCells || chars > maxChars) {
    throw Error('超过预览容量（10 万行、200 万个单元格或 32 M 字符），请拆分数据')
  }
}

export async function readImport(file: File, progress: Progress = () => {}): Promise<Source> {
  const excel = /\.xlsx$/i.test(file.name)
  const limit = excel ? 8 : 64
  if (file.size > limit * 1024 * 1024) throw Error('请选择 ' + limit + ' MiB 以内的文件')
  const rows: Source['rows'] = []
  let columns: string[] = []
  let chars = 0
  function add(row: Source['rows'][number]) {
    if (!columns.length) {
      columns = row.map(v => v?.trim() ?? '')
      if (columns.some(c => !c) || new Set(columns).size !== columns.length || !columns.length) throw Error('首行字段名不能为空或重复')
      return
    }
    if (row.length !== columns.length) throw Error('数据列数与首行不一致')
    for (const v of row) chars += v?.length ?? 0
    checkSize(rows.length + 1, columns.length, chars)
    rows.push(row)
  }
  if (/\.json$/i.test(file.name)) {
    const input = JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(await file.arrayBuffer()))
    if (!Array.isArray(input) || !input.length || !input[0] || typeof input[0] !== 'object') throw Error('请选择非空 JSON 对象数组')
    const names = Object.keys(input[0])
    if (names.some(n=>n!==n.trim())) throw Error('JSON 字段名首尾不能包含空格')
    add(names)
    for (const row of input) {
      if (!row || typeof row!=='object' || Array.isArray(row) || Object.keys(row).length!==names.length ||
        names.some(n=>!Object.hasOwn(row,n))) throw Error('JSON 各行字段必须一致')
      add(names.map(n=>{
        const v = row[n]
        if (v===null || typeof v==='string') return v
        if (typeof v==='boolean' || Number.isSafeInteger(v)) return String(v)
        throw Error('JSON 仅支持标量，长整数和小数请使用字符串')
      }))
    }
    progress(rows.length)
  } else if (excel) {
    const { readSheet } = await import('read-excel-file/browser')
    const sheet = await readSheet(file, { trim: false, parseNumber: n => n })
    progress(0)
    for (const row of sheet) add(row.map(v => v === null ? null : v instanceof Date
      ? v.toISOString().replace('T', ' ').replace(/ 00:00:00.000Z$/, '').replace(/Z$/, '') : String(v)))
  } else {
    const { parse } = await import('csv-parse/browser/esm')
    // Keep decoder and parser state across chunks, including quoted newlines and UTF-8 boundaries.
    const decoder = new TextDecoder('utf-8', { fatal: true })
    // The ESM bundle provides its own stream implementation without Node typings.
    type CsvStream = {
      write(text: string): void
      on(event: 'error', handler: (error: Error) => void): void
      once(event: 'finish' | 'error', handler: () => void): void
      end(): void
    }
    const parser = parse({ bom: true, skip_empty_lines: true, max_record_size: 8 * 1024 * 1024,
      on_record(record: string[]) { add(record); return null } }) as unknown as CsvStream
    const chunk = 256 * 1024
    let failed: Error | undefined
    parser.on('error', (error: Error) => { failed = error })
    for (let start = 0; start < file.size; start += chunk) {
      const part = file.size <= chunk ? file : file.slice(start, start + chunk)
      const text = decoder.decode(await part.arrayBuffer(), { stream: start + chunk < file.size })
      parser.write(text)
      // Yield to the browser between reads, including when the source is cached.
      await new Promise(resolve => setTimeout(resolve, 0))
      if (failed) throw failed
      progress(rows.length)
    }
    await new Promise<void>((resolve, reject) => {
      parser.once('error', reject)
      parser.once('finish', resolve)
      parser.end()
    })
  }
  if (!rows.length) throw Error('文件没有可导入的数据行')
  progress(rows.length)
  return { columns, rows }
}

export async function readTable(fetch: (page: number) => Promise<TablePage>, progress: Progress): Promise<TablePage> {
  const first = await fetch(1)
  const rows: TablePage['rows'] = []
  const keys: NonNullable<TablePage['rowKeys']> = []
  const seen = new Set<string>()
  const schema = (p: TablePage) => JSON.stringify([p.columns,p.keyColumns,p.fieldTypes])
  const expected = schema(first)
  let chars = 0
  for (let page = 1; ; page++) {
    const block = page === 1 ? first : await fetch(page)
    if (schema(block) !== expected) throw Error('读取期间表结构发生变化，请重新读取')
    if (block.shortened || block.sqlColumns?.some(c => c.binary || c.unsupported)) throw Error('表中存在截断值、二进制或不支持的字段')
    if (first.hasNext && (!block.stableOrder || !block.keyColumns?.length || !block.rows.length)) throw Error('跨页读取需要稳定的主键顺序，请核对源表')
    for (const [i,row] of block.rows.entries()) {
      const key = block.rowKeys?.[i] ?? null
      if (first.hasNext) {
        const id = JSON.stringify(key)
        if (!key?.length || seen.has(id)) throw Error('主键缺失或重复，请确认读取期间表数据没有变化')
        seen.add(id)
      }
      for (const v of row) chars += v?.length ?? 0
      checkSize(rows.length + 1, first.columns.length, chars)
      rows.push(row)
      keys.push(key)
    }
    progress(rows.length)
    if (!block.hasNext) return { ...first, rows, rowKeys: keys, hasNext: false }
  }
}

export function project(data: Source, mapping: string[], emptyNull: boolean): Source {
  const indices = mapping.flatMap((name, i) => name ? [i] : [])
  const columns = indices.map(i => mapping[i])
  if (mapping.length !== data.columns.length || !columns.length || new Set(columns).size !== columns.length) throw Error('请选择不重复的目标字段')
  const rows = data.rows.map(row => indices.map(i => emptyNull && row[i] === '' ? null : row[i]))
  return { columns, rows }
}

export function inserts(data: Source, mapping: string[], emptyNull: boolean): RowEdit[] {
  const { columns, rows } = project(data, mapping, emptyNull)
  return rows.map(row => ({ mode: 'insert', values: columns.map((column, i) => ({ column, value: row[i] })) }))
}

export function differences(left: Field[], right: Field[]) {
  const describe = (f?: Field) => f ? [f.dataType, f.nullable ? 'NULL' : 'NOT NULL',
    f.primary && 'PK ' + f.primary, f.identity && '标识', f.generated && '生成列',
    f.defaultValue != null && '默认 ' + JSON.stringify(f.defaultValue), f.comment].filter(Boolean).join(' ') : '—'
  const a = new Map(left.map(f => [f.name, describe(f)]))
  const b = new Map(right.map(f => [f.name, describe(f)]))
  return [...new Set([...a.keys(), ...b.keys()])].filter(k => a.get(k) !== b.get(k))
    .map(k => [k, a.get(k) ?? '—', b.get(k) ?? '—'])
}

export function compareRows(a: TablePage, b: TablePage) {
  if (!a.keyColumns?.length || JSON.stringify(a.keyColumns) !== JSON.stringify(b.keyColumns)) throw Error('数据比对需要相同的主键字段')
  const rows = (page: TablePage) => {
    if (page.shortened || page.hasNext || page.sqlColumns?.some(c => c.binary || c.unsupported)) throw Error('整表比对需要完整数据，且不含截断或特殊字段')
    const map = new Map<string, (string | null)[]>()
    page.rows.forEach((row, i) => {
      const key = page.rowKeys?.[i]
      if (!key || map.has(JSON.stringify(key))) throw Error('缺少可用的唯一主键')
      map.set(JSON.stringify(key), row)
    })
    return map
  }
  const left = rows(a), right = rows(b)
  const result: string[][] = []
  const common = a.columns.map((name, i) => ({ name, i, j: b.columns.indexOf(name) })).filter(c => c.j >= 0)
  for (const key of new Set([...left.keys(), ...right.keys()])) {
    const x = left.get(key), y = right.get(key)
    if (!x || !y) result.push([key, x ? '仅源表' : '仅目标表', ''])
    else {
      const diff = common.filter(c => x[c.i] !== y[c.j])
      if (diff.length) result.push([key, '值不同', diff.map(c => c.name).join(', ')])
    }
  }
  return result
}

export async function gridFile(data:Source,format:'xlsx'|'json') {
  if (format==='json') {
    if (new Set(data.columns).size!==data.columns.length || data.columns.some(n=>!n || n!==n.trim())) throw Error('JSON 字段名不能重复、为空或带首尾空格')
    return new TextEncoder().encode(JSON.stringify(data.rows.map(row=>Object.fromEntries(data.columns.map((n,i)=>[n,row[i]])))))
  }
  if (data.columns.length>16384 || [data.columns,...data.rows].some(row=>row.some(c=>c && c.length>32767))) throw Error('超过 Excel 列数或单元格长度限制')
  const {default:write} = await import('write-excel-file/browser')
  const file = write([data.columns.map(value=>({value,type:String,fontWeight:'bold' as const})),
    ...data.rows.map(row=>row.map(value=>value===null ? null : {value,type:String}))])
  return new Uint8Array(await file.toArrayBuffer())
}
