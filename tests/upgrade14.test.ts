import { expect, it } from 'vitest'
import { parameterQuery } from '../src/query-range'
import { keyDiff, type SchemaKeys } from '../src/schema-tools'

it('ignores literals and comments and reuses named text parameters', () => {
  const sql = "SELECT {{id}}, '{{id}}', {{id}} /* {{skip}} */ -- {{end}}"
  expect(parameterQuery(sql,'sqlServer')).toEqual({names:['id'],text:"SELECT @P1, '{{id}}', @P1 /* {{skip}} */ -- {{end}}"})
  expect(parameterQuery('SELECT $$ {{skip}} $$, {{n}}','postgres').text).toContain("current_setting('datapilot.p0')")
  expect(parameterQuery('SELECT {{x}},{{y}}','mysql').text).toBe('SELECT @datapilot_p0,@datapilot_p1')
  expect(()=>parameterQuery('SELECT {{missing','mysql')).toThrow()
})
it('orders composite indexes and keys and never copies untrusted checks', () => {
  const a:SchemaKeys = {keys:[['','t','ix','INDEX','id','ASC'],['','t','ix','INDEX','code','DESC'],
    ['','t','PRIMARY','PRIMARY KEY','id','ASC']],links:[['','t','code','','lookup','id','fk','CASCADE','NO ACTION']],
    checks:[['','t','ck','untrusted']] }
  const b:SchemaKeys = {keys:[],links:[],checks:[]}
  const cols = [['','t','id'],['','t','code'],['','lookup','id']]
  const {sql,rows} = keyDiff(a,b,cols,'mysql','dest')
  expect(rows.length).toBe(4)
  expect(sql).toContain('(`id`, `code` DESC)')
  expect(sql).toContain('ADD PRIMARY KEY (`id`)')
  expect(sql).toContain('REFERENCES `dest`.`lookup` (`id`) ON DELETE CASCADE')
  expect(sql).not.toContain('untrusted')
  expect(keyDiff(a,a,cols,'mysql','dest').rows).toEqual([])
  expect(keyDiff(a,b,[],'mysql','dest').sql).toBe('')
  a.links[0][7]='invalid'
  expect(keyDiff(a,b,cols,'mysql','dest').sql).not.toContain('FOREIGN KEY')
})
