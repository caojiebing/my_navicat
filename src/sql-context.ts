import type { Engine } from './model'

export interface SqlName {
  value: string
  quoted: boolean
}

interface Token extends SqlName {
  raw: string
  start: number
  end: number
  kind: 'name' | 'hidden' | 'symbol' | 'boundary'
  open?: boolean
}

export interface Source {
  path: SqlName[]
  alias?: SqlName
}

const quotedNames = /\[(?:[^\]]|\]\])*(?:\]|$)|\x60(?:[^\x60]|\x60\x60)*(?:\x60|$)|"(?:[^"]|"")*(?:"|$)/
const standardStrings = /[eE]'(?:[^'\\]|\\[\s\S]|'')*(?:'|$)|'(?:[^']|'')*(?:'|$)/
const mysqlStrings = /'(?:[^'\\]|\\[\s\S]|'')*(?:'|$)|"(?:[^"\\]|\\[\s\S]|"")*(?:"|$)/
const dollarStrings = /(\$[a-zA-Z_]\w*\$|\$\$)[\s\S]*?(?:\1|$)/
const comments = /--[^\r\n]*|\/\*[\s\S]*?(?:\*\/|$)/
const words = /[$#_\p{L}\p{M}\p{N}]+|[^\s]/u
const go = /^[ \t]*GO(?:[ \t]+\d+)?[ \t]*(?:--[^\r\n]*)?$/im
const sourceWords = new Set(['FROM', 'JOIN', 'UPDATE', 'INTO', 'TABLE'])
const clauseWords = new Set([
  'FROM', 'JOIN', 'LEFT', 'RIGHT', 'FULL', 'INNER', 'OUTER', 'CROSS', 'NATURAL', 'LATERAL',
  'ON', 'USING', 'WHERE', 'GROUP', 'ORDER', 'HAVING', 'LIMIT', 'OFFSET', 'FETCH', 'FOR',
  'UNION', 'INTERSECT', 'EXCEPT', 'SET', 'VALUES', 'RETURNING', 'OUTPUT', 'WITH', 'SELECT',
])
const word = (token?: Token) => token?.kind === 'name' && !token.quoted ? token.value.toUpperCase() : ''

function lex(sql: string, engine: Engine): Token[] {
  const patterns = [comments, quotedNames, engine === 'mysql' ? mysqlStrings : standardStrings, words]
  if (engine === 'postgres') patterns.unshift(dollarStrings)
  if (engine === 'mysql') patterns.unshift(/#[^\r\n]*/)
  if (engine === 'sqlServer') patterns.unshift(go)
  const matcher = new RegExp(patterns.map(pattern => pattern.source).join('|'), 'gimu')
  return Array.from(sql.matchAll(matcher), match => {
    const raw = match[0]
    const start = match.index
    const base = { raw, start, end: start + raw.length, value: raw, quoted: false }
    const goLine = engine === 'sqlServer' && /^[ \t]*GO(?:[ \t]+\d+)?[ \t]*(?:--[^\r\n]*)?$/i.test(raw) &&
      /^[ \t]*$/.test(sql.slice(sql.lastIndexOf('\n', start - 1) + 1, start)) &&
      /^(?:\r?\n|$)/.test(sql.slice(base.end))
    if (raw === ';' || goLine) return { ...base, kind: 'boundary' }
    if (/^["[\x60]/.test(raw) && !(engine === 'mysql' && raw[0] === '"')) {
      const end = raw[0] === '[' ? ']' : raw[0]
      const doubled = end + end
      const body = raw.slice(1).replaceAll(doubled, '\u0000')
      const closed = body.endsWith(end)
      return { ...base, quoted: true, open: !closed, kind: 'name',
        value: (closed ? body.slice(0, -1) : body).replaceAll('\u0000', end) }
    }
    if (/^(?:--|\/\*|[eE]?'|\$[^$]*\$)/.test(raw) || (engine === 'mysql' && /^[#"]/.test(raw))) {
      const delimiter = match[1]
      const quote = raw[0] === '"' ? '"' : "'"
      const content = raw.slice(raw.indexOf(quote) + 1)
      const backslashEscaped = engine === 'mysql' || /^[eE]'/.test(raw)
      const text = backslashEscaped ? content.replace(/\\[\s\S]/g, ' ') : content
      let end = text.length
      while (end && text[end - 1] === quote) end--
      const open = raw.startsWith('--') || raw.startsWith('#') || (raw.startsWith('/*')
        ? !raw.endsWith('*/')
        : delimiter ? raw.length === delimiter.length || !raw.endsWith(delimiter)
          : (text.length - end) % 2 === 0)
      return { ...base, kind: 'hidden', open }
    }
    return { ...base, kind: /^[$#_\p{L}\p{M}\p{N}]+$/u.test(raw) ? 'name' : 'symbol' }
  })
}

function queryScope(tokens: Token[], cursor: number) {
  const open: number[] = []
  for (let i = 0; i < tokens.length && tokens[i].start < cursor; i++) {
    if (tokens[i].raw === '(') open.push(i)
    if (tokens[i].raw === ')') open.pop()
  }
  const nested = open.reverse().find(index => ['SELECT', 'WITH'].includes(word(tokens[index + 1])))
  const result: Token[] = []
  let depth = 0
  for (const token of tokens.slice(nested === undefined ? 0 : nested + 1)) {
    if (token.raw === '(') {
      if (depth === 0) result.push(token)
      depth++
    }
    else if (token.raw === ')') {
      if (!depth && nested !== undefined) break
      depth--
      if (depth === 0) result.push(token)
    } else if (depth === 0 && token.kind !== 'hidden') result.push(token)
  }
  return result
}

function readSources(tokens: Token[]) {
  const sources: Source[] = []
  const seen = new Set<string>()
  let fromList = false
  for (let i = 0; i < tokens.length; i++) {
    const keyword = word(tokens[i])
    if (keyword === 'FROM' || keyword === 'JOIN') fromList = true
    else if (clauseWords.has(keyword)) fromList = false
    if (!['FROM', 'JOIN', 'UPDATE', 'INTO'].includes(keyword) && !(tokens[i].raw === ',' && fromList)) continue
    let index = i + 1
    if (word(tokens[index]) === 'ONLY') index++
    if (tokens[index]?.kind !== 'name' || clauseWords.has(word(tokens[index]))) continue
    const path: SqlName[] = [tokens[index++]]
    while (tokens[index]?.raw === '.') {
      index++
      if (tokens[index]?.kind === 'name') path.push(tokens[index++])
      else if (tokens[index]?.raw === '.') path.push({ value: '', quoted: false })
      else break
    }
    if (word(tokens[index]) === 'AS') index++
    const alias = tokens[index]?.kind === 'name' && !clauseWords.has(word(tokens[index])) ? tokens[index] : undefined
    const key = JSON.stringify([...path, alias].map(part => part?.value))
    if (seen.has(key)) continue
    seen.add(key)
    sources.push({ path, alias })
  }
  return sources
}

export function sqlContext(sql: string, cursor: number, engine: Engine) {
  const tokens = lex(sql, engine)
  if (tokens.some(token => token.kind === 'hidden' && token.start < cursor &&
    (token.end > cursor || (token.end === cursor && token.open)))) return
  let boundary = -1
  for (let i = 0; i < tokens.length && tokens[i].end <= cursor; i++) {
    if (tokens[i].kind === 'boundary') boundary = i
  }
  const next = tokens.findIndex(token => token.kind === 'boundary' && token.start >= cursor)
  const statement = tokens.slice(boundary + 1, next < 0 ? undefined : next)
  const active = statement.find(token => token.kind === 'name' && token.start <= cursor && token.end >= cursor)
  const start = active?.start ?? cursor
  const before = statement.filter(token => token.end <= start && token.kind !== 'hidden')
  const qualifier: SqlName[] = []
  let index = before.length - 1
  while (before[index]?.raw === '.') {
    index--
    if (before[index]?.kind === 'name') qualifier.unshift(before[index--])
    else if (before[index]?.raw === '.') qualifier.unshift({ value: '', quoted: false })
    else break
  }
  const previous = word(before[index])
  const prior = word(before[index - 1])
  const scope = queryScope(statement, cursor)
  const lastClause = scope.filter(token => token.end <= start && clauseWords.has(word(token))).pop()
  const relation = sourceWords.has(previous) || (previous === 'ONLY' && prior === 'FROM') ||
    (before[index]?.raw === ',' && ['FROM', 'JOIN'].includes(word(lastClause)))
  const database = previous === 'USE' || previous === 'DATABASE'
  return {
    start, end: active?.end ?? cursor, typed: sql.slice(start, cursor), quote: active?.quoted ? active.raw[0] : '',
    qualifier, previous, empty: index < 0 && !qualifier.length,
    mode: database ? 'database' as const : relation ? 'relation' as const : 'expression' as const,
    sources: readSources(scope),
  }
}

export function quoteSqlName(engine: Engine, name: string) {
  if (engine === 'sqlServer') return '[' + name.replaceAll(']', ']]') + ']'
  const quote = engine === 'mysql' ? '\x60' : '"'
  return quote + name.replaceAll(quote, quote + quote) + quote
}
