import { expect, it } from 'vitest'
import { diagram, schemaDiff, type Rows } from '../src/schema-tools'

it('emits only nullable ordinary additions to existing tables with quoted target identifiers', () => {
  const base = ['','user','id','int','NO',null,'']
  const rows: Rows = [base,...['varchar(80)','int; DELETE','decimal(12,2)'].map(t=>['','user',t,t,'YES',null,'']),
    ['','user','seq','int','YES',null,'identity'],['','user','d','int','YES','1',''],
    ['','user','n','int','NO',null,''],['','missing','id','int','YES',null,'']]
  const diff = schemaDiff(rows,[base,['','user','old','int','YES',null,'']],'mysql','b`x')
  expect(diff.rows).toHaveLength(8)
  expect(diff.sql.split('\n')).toEqual(['ALTER TABLE `b``x`.`user` ADD `varchar(80)` varchar(80) NULL;',
    'ALTER TABLE `b``x`.`user` ADD `decimal(12,2)` decimal(12,2) NULL;'])
})
it('matches exact schema and does not alter existing types', () => {
  const rows = [['a','t','id','int','YES',null,'']]
  const target = [['a','t','id','bigint','YES',null,'']]
  expect(schemaDiff(rows,target,'sqlServer','db').sql).toBe('')
  const changed = [...rows,['a','t','n]','nvarchar(20)','YES',null,'']]
  expect(schemaDiff(changed,target,'sqlServer','db').sql).toBe('ALTER TABLE [a].[t] ADD [n]]] nvarchar(20) NULL;')
  expect(schemaDiff([...rows,['a','t','email','character varying(55)','YES',null,'']],rows,'postgres','db').sql)
    .toBe('ALTER TABLE "a"."t" ADD "email" character varying(55) NULL;')
})
it('keeps both keys and direct neighbors without merging same names across schemas', () => {
  const cols = [['a','t','id'],['a','t','code'],['b','t','id'],['b','t','code'],['b','u','id']]
  const links = ['id','code'].map(name=>['a','t',name,'b','t',name,'fk'])
  const result = diagram(cols,[...links,['b','t','id','b','u','id','fk2']],'a.t')
  expect(result.nodes.map(t=>t.label)).toEqual(['a.t','b.t'])
  expect(result.edges).toHaveLength(2)
})
