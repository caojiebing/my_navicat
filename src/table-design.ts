import type { Engine, Field, Relation } from './model'

export const columnTypes: Record<Engine, string[]> = {
  mysql: ['varchar(255)', 'char(1)', 'text', 'tinyint', 'smallint', 'int', 'bigint', 'decimal(18,2)', 'float', 'double', 'date', 'datetime', 'timestamp', 'time', 'json', 'varbinary(255)', 'blob'],
  postgres: ['varchar(255)', 'char(1)', 'text', 'smallint', 'integer', 'bigint', 'numeric(18,2)', 'real', 'double precision', 'boolean', 'date', 'timestamp', 'timestamptz', 'time', 'jsonb', 'uuid', 'bytea'],
  sqlServer: ['nvarchar(255)', 'varchar(255)', 'nchar(1)', 'char(1)', 'nvarchar(max)', 'tinyint', 'smallint', 'int', 'bigint', 'decimal(18,2)', 'real', 'float', 'bit', 'date', 'datetime2', 'datetimeoffset', 'time', 'uniqueidentifier', 'varbinary(max)'],
}

export function quoteIdentifier(engine: Engine, name: string) {
  const [open, close] = engine === 'mysql' ? ['`', '`'] : engine === 'sqlServer' ? ['[', ']'] : ['"', '"']
  return open + name.replaceAll(close, close + close) + close
}

export function createIndexSql(engine: Engine, table: Relation, name: string, columns: string[], unique: boolean, descending: string[] = [], include: string[] = []) {
  const label = name.trim()
  if (!label || /[\u0000-\u001f]/.test(label)) throw new Error('请输入有效的索引名。')
  if (!columns.length) throw new Error('请选择至少一个索引字段。')
  const quote = (part: string) => quoteIdentifier(engine, part)
  const target = [table.schema ?? table.database, table.name].map(quote).join('.')
  if (include.length && (engine === 'mysql' || include.some(col => columns.includes(col)))) throw new Error('包含字段无效')
  const keys = columns.map(col => quote(col) + (descending.includes(col) ? ' DESC' : ''))
  const extra = include.length ? ' INCLUDE (' + include.map(quote).join(', ') + ')' : ''
  return `CREATE ${unique ? 'UNIQUE ' : ''}INDEX ${quote(label)} ON ${target} (${keys.join(', ')})${extra};`
}

export function supportsTypeSize(engine: Engine, dataType: string) {
  const base = dataType.split('(')[0]
  return /\(\d/.test(dataType) && columnTypes[engine].some(type => type.startsWith(base + '('))
}

export function columnTypeWithSize(engine: Engine, dataType: string, dimensions: string) {
  const size = dimensions.trim()
  if (!size || !supportsTypeSize(engine, dataType)) return dataType
  const pattern = dataType.includes(',') ? /^\d{1,6}\s*,\s*\d{1,6}$/ : /^\d{1,6}$/
  if (!pattern.test(size)) throw new Error('请输入有效的长度或精度。')
  return dataType.replace(/\([^)]*\)/, `(${size})`)
}

export interface NewTableColumn {
  name: string
  comment?: string
  dataType: string
  dimensions: string
  nullable: boolean
  primary: boolean
}

export function createTableSql(engine: Engine, table: Relation, columns: NewTableColumn[]) {
  const quote = (name: string) => quoteIdentifier(engine, name)
  const validateName = (value: string, label: string) => {
    const name = value.trim()
    const length = engine === 'postgres' ? new TextEncoder().encode(name).length
      : engine === 'mysql' ? Array.from(name).length : name.length
    const limit = engine === 'postgres' ? 63 : engine === 'mysql' ? 64 : 128
    if (!name || length > limit || Array.from(name).some(char => char.charCodeAt(0) < 32)) {
      throw new Error(`${label}无效或超过数据库的名称长度限制。`)
    }
    return name
  }
  const name = validateName(table.name, '表名')
  const namespace = engine === 'mysql' ? table.database : table.schema
  if (!namespace) throw new Error('请选择表所在的架构。')
  if (!columns.length) throw new Error('请至少新增一个字段。')
  const target = `${quote(namespace)}.${quote(name)}`
  const comments: string[] = []
  const unicode = (text: string) => "N'" + text.replaceAll("'", "''") + "'"
  const used = new Set<string>()
  const keys: string[] = []
  const definitions = columns.map((column, index) => {
    const field = validateName(column.name, `第 ${index + 1} 行字段名`)
    const key = engine === 'postgres' ? field : field.toLowerCase()
    if (used.has(key)) throw new Error(`字段名重复：${field}`)
    used.add(key)
    if (!columnTypes[engine].includes(column.dataType)) throw new Error(`第 ${index + 1} 行数据类型无效。`)
    const type = columnTypeWithSize(engine, column.dataType, column.dimensions)
    if (column.primary) keys.push(quote(field))
    const definition = `${quote(field)} ${type} ${column.nullable && !column.primary ? 'NULL' : 'NOT NULL'}`
    const comment = column.comment?.trim()
    if (!comment) return definition
    if (/[\0\r\n]/.test(comment) || (engine === 'mysql' && Array.from(comment).length > 1024)
      || (engine === 'sqlServer' && comment.length > 3750)) {
      throw new Error(`第 ${index + 1} 行备注含无效字符或超过长度限制。`)
    }
    if (engine === 'sqlServer') {
      comments.push(`EXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=${unicode(comment)},`
        + ` @level0type=N'SCHEMA', @level0name=${unicode(namespace)}, @level1type=N'TABLE', @level1name=${unicode(name)},`
        + ` @level2type=N'COLUMN', @level2name=${unicode(field)};`)
    } else {
      const literal = "'" + comment.replaceAll('\\', '\\\\').replaceAll("'", "''") + "'"
      if (engine === 'mysql') return definition + ' COMMENT ' + literal
      comments.push(`COMMENT ON COLUMN ${target}.${quote(field)} IS E${literal};`)
    }
    return definition
  })
  if (keys.length) definitions.push(`PRIMARY KEY (${keys.join(', ')})`)
  const create = `CREATE TABLE ${target} (\n  ${definitions.join(',\n  ')}\n);`
  const script = [create, ...comments].join('\n')
  if (engine !== 'sqlServer' || !comments.length) return script
  return [
    "IF @@TRANCOUNT > 0 THROW 50000, N'请先结束当前事务。', 1;",
    'BEGIN TRY', 'BEGIN TRANSACTION;', script, 'COMMIT TRANSACTION;', 'END TRY',
    'BEGIN CATCH', 'IF @@TRANCOUNT > 0 ROLLBACK TRANSACTION;', 'THROW;', 'END CATCH;',
  ].join('\n')
}

// Read top-level entries of SHOW CREATE TABLE, including quoted or multiline definitions.
function mysqlDefinitions(ddl: string) {
  const definitions: string[] = []
  let depth = 0
  let start = 0
  for (const token of ddl.matchAll(/'(?:''|\\[\s\S]|[^'\\])*'|"(?:""|\\[\s\S]|[^"\\])*"|`(?:``|[^`])*`|\/\*[\s\S]*?\*\/|[(),]/g)) {
    const end = token.index
    if (token[0] === '(' && depth++ === 0) start = end + 1
    if ((token[0] === ')' && --depth === 0) || (token[0] === ',' && depth === 1)) {
      definitions.push(ddl.slice(start, end).trim())
      start = end + 1
      if (depth === 0) break
    }
  }
  return definitions
}

function mysqlColumn(ddl: string, name: string) {
  const prefix = quoteIdentifier('mysql', name) + ' '
  const definition = mysqlDefinitions(ddl).find(part => part.startsWith(prefix))
  if (!definition) throw new Error('无法读取该字段的完整定义，请刷新表结构。')
  return definition.slice(prefix.length)
}

export function columnChangeSql(engine: Engine, table: Relation, operation:
  | { kind: 'add'; name: string; dataType: string; nullable: boolean }
  | { kind: 'edit'; field: Field; dataType: string; nullable: boolean }
  | { kind: 'drop'; field: Field }
  | { kind: 'move'; field: Field; after?: Field }, ddl = '') {
  const quote = (name: string) => quoteIdentifier(engine, name)
  const target = [table.schema ?? table.database, table.name].map(quote).join('.')
  const alter = `ALTER TABLE ${target} `
  if (operation.kind === 'drop') return `${alter}DROP COLUMN ${quote(operation.field.name)};`
  if (operation.kind === 'move') {
    if (engine !== 'mysql') throw new Error('当前数据库不支持直接调整列顺序。')
    const { field, after } = operation
    const placement = after ? `AFTER ${quote(after.name)}` : 'FIRST'
    return `${alter}MODIFY COLUMN ${quote(field.name)} ${mysqlColumn(ddl, field.name)} ${placement};`
  }
  const { dataType, nullable } = operation
  const nullability = nullable ? 'NULL' : 'NOT NULL'
  if (operation.kind === 'add') {
    return `${alter}ADD${engine === 'sqlServer' ? '' : ' COLUMN'} ${quote(operation.name)} ${dataType} ${nullability};`
  }
  const { field } = operation
  const column = quote(field.name)
  const typeChanged = dataType !== field.dataType
  if (engine === 'mysql') {
    const definition = mysqlColumn(ddl, field.name)
    const end = field.dataType.length
    if (definition.slice(0, end).toLowerCase() !== field.dataType.toLowerCase() || (definition[end] && definition[end] !== ' ')) {
      throw new Error('字段定义与当前类型不一致，请刷新后重试。')
    }
    let attributes = definition.slice(end)
    if (nullable !== field.nullable) {
      // The server prints nullability before DEFAULT, expressions and comments.
      const boundary = attributes.search(/\s+(?:DEFAULT|COMMENT|AUTO_INCREMENT|ON UPDATE|GENERATED|AS|CHECK)\b/i)
      const head = boundary === -1 ? attributes : attributes.slice(0, boundary)
      const tail = boundary === -1 ? '' : attributes.slice(boundary)
      attributes = head.replace(/\s+(?:NOT\s+)?NULL\b/i, '') + ' ' + nullability
        + (nullable ? tail : tail.replace(/^\s+DEFAULT\s+NULL\b/i, ''))
    }
    return `${alter}MODIFY COLUMN ${column} ${dataType}${attributes};`
  }
  if (engine === 'sqlServer') return `${alter}ALTER COLUMN ${column} ${dataType} ${nullability};`
  const changes: string[] = []
  if (typeChanged) changes.push(`ALTER COLUMN ${column} TYPE ${dataType}`)
  if (nullable !== field.nullable) changes.push(`ALTER COLUMN ${column} ${nullable ? 'DROP' : 'SET'} NOT NULL`)
  return alter + changes.join(',\n  ') + ';'
}
