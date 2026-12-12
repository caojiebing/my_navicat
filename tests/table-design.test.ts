import { expect, it } from 'vitest'
import type { Field } from '../src/model'
import { columnChangeSql, createIndexSql, createTableSql } from '../src/table-design'

const field: Field = {
  name: 'description', dataType: 'varchar(25)', nullable: false, defaultValue: '',
  comment: '列说明', definition: '', primary: null, identity: false, generated: false, unsupported: false,
}
const table = { database: 'test-db', schema: null, name: 'records' }
const definition = "varchar(25) NOT NULL DEFAULT '' COMMENT '列说明, (第一行)\n第二行'"
const ddl = "CREATE TABLE `test-db`.`records` (\n  `id` int NOT NULL,\n"
  + "  `description` " + definition + ",\n  PRIMARY KEY (`id`)\n);"

it('moves MySQL columns using the original definition, including multiline remarks', () => {
  expect(columnChangeSql('mysql', table, { kind: 'move', field }, ddl))
    .toBe("ALTER TABLE `test-db`.`records` MODIFY COLUMN `description` " + definition + " FIRST;")
  expect(columnChangeSql('mysql', table, { kind: 'move', field, after: { ...field, name: 'id' } }, ddl))
    .toContain(" AFTER `id`;")
  expect(() => columnChangeSql('mysql', table, { kind: 'move', field }, '')).toThrow('完整定义')
})

it('edits MySQL type and nullability while preserving defaults and remarks', () => {
  expect(columnChangeSql('mysql', table, { kind: 'edit', field, dataType: 'varchar(50)', nullable: true }, ddl))
    .toContain("varchar(50) NULL DEFAULT '' COMMENT '列说明, (第一行)\n第二行'")
})

it('uses the corresponding ADD, DROP and type syntax for each database', () => {
  const name = 'a]b'
  expect(columnChangeSql('sqlServer', { ...table, schema: 'dbo' }, { kind: 'add', name, dataType: 'int', nullable: true }))
    .toBe('ALTER TABLE [dbo].[records] ADD [a]]b] int NULL;')
  expect(columnChangeSql('postgres', { ...table, schema: 'public' }, { kind: 'drop', field }))
    .toBe('ALTER TABLE "public"."records" DROP COLUMN "description";')
  expect(columnChangeSql('postgres', { ...table, schema: 'public' }, { kind: 'edit', field, dataType: 'text', nullable: true }))
    .toBe('ALTER TABLE "public"."records" ALTER COLUMN "description" TYPE text,\n  ALTER COLUMN "description" DROP NOT NULL;')
})

it('creates a table with the entered field order, quoted names, sizes and composite primary key', () => {
  const fields = [
    { name: 'tenant', dataType: 'varchar(255)', dimensions: '16', nullable: true, primary: true },
    { name: 'record`id', dataType: 'bigint', dimensions: '', nullable: false, primary: true },
    { name: 'score', dataType: 'decimal(18,2)', dimensions: '10, 2', nullable: true, primary: false },
  ]
  expect(createTableSql('mysql', table, fields)).toBe([
    'CREATE TABLE `test-db`.`records` (',
    '  `tenant` varchar(16) NOT NULL,',
    '  `record``id` bigint NOT NULL,',
    '  `score` decimal(10, 2) NULL,',
    '  PRIMARY KEY (`tenant`, `record``id`)',
    ');',
  ].join('\n'))
  expect(createTableSql('postgres', { ...table, schema: 'public' }, fields.slice(0, 1))).toContain('CREATE TABLE "public"."records"')
  expect(createTableSql('sqlServer', { ...table, schema: 'dbo' }, fields.slice(0, 1))).toContain('CREATE TABLE [dbo].[records]')
})

it('rejects empty grids, duplicate field names and unrecognized field types', () => {
  const column = { name: 'item', dataType: 'int', dimensions: '', nullable: true, primary: false }
  expect(() => createTableSql('mysql', table, [])).toThrow('至少')
  expect(() => createTableSql('mysql', table, [column, { ...column, name: 'ITEM' }])).toThrow('重复')
  expect(() => createTableSql('mysql', table, [{ ...column, dataType: 'invalid' }])).toThrow('数据类型')
})

it('quotes index names and fields and preserves the chosen key order', () => {
  expect(createIndexSql('mysql', table, 'ix`pair', ['tenant', 'id'], true))
    .toBe('CREATE UNIQUE INDEX `ix``pair` ON `test-db`.`records` (`tenant`, `id`);')
  expect(createIndexSql('postgres', { ...table, schema: 'public' }, 'index', ['id'], false))
    .toBe('CREATE INDEX "index" ON "public"."records" ("id");')
  expect(createIndexSql('sqlServer', { ...table, schema: 'dbo' }, 'ix', ['id]key'], false))
    .toBe('CREATE INDEX [ix] ON [dbo].[records] ([id]]key]);')
  expect(() => createIndexSql('mysql', table, 'ix', [], false)).toThrow('至少')
})

it('writes escaped field comments in each dialect and skips blank comments', () => {
  const field = { name: "user's", dataType: 'bigint', dimensions: '', nullable: true, primary: false, comment: "用户's\\ID" }
  expect(createTableSql('mysql', table, [field])).toContain("NULL COMMENT '用户''s\\\\ID'")
  expect(createTableSql('postgres', { ...table, schema: 'public' }, [field]))
    .toContain(`COMMENT ON COLUMN "public"."records"."user's" IS E'用户''s\\\\ID';`)
  const sql = createTableSql('sqlServer', { ...table, schema: "d'bo" }, [field])
  expect(sql).toContain("@name=N'MS_Description', @value=N'用户''s\\ID'")
  expect(sql).toContain("@level0name=N'd''bo'")
  expect(sql).toContain("@level2name=N'user''s'")
  expect(createTableSql('mysql', table, [{ ...field, comment: '  ' }])).not.toContain('COMMENT')
  expect(() => createTableSql('mysql', table, [{ ...field, comment: '字'.repeat(1025) }])).toThrow('备注')
})
