import { expect, it } from 'vitest'
import { condition, emptyQuery, joinFields, removeOutput, removeTable } from '../src/visual-query'
import { planSteps } from '../src/plan-steps'

it('normalizes drag direction and rekeys remaining references after removing a table', () => {
  const q = emptyQuery()
  q.tables = ['orders','customers','cities'].map(name => ({ database:'demo', schema:null, name }))
  q.joins = q.tables.slice(1).map(() => ({ kind:'LEFT', left:'', right:'' }))
  joinFields(q, '1.id', '0.customer_id')
  joinFields(q, '1.city', '2.id')
  expect(q.joins[0]).toMatchObject({ left:'0.customer_id', right:'1.id' })
  q.filters = [condition('1.id'), condition('2.city.name')]
  q.orders = [{ field:'2.city.name', descending:false }]
  removeTable(q, 1)
  expect(q.joins).toEqual([{ kind:'LEFT', left:'', right:'1.id' }])
  expect(q.filters).toEqual([condition('1.city.name')])
  expect(q.orders[0].field).toBe('1.city.name')
})

it('keeps sorting and HAVING bound to the intended output', () => {
  const q = emptyQuery()
  q.outputs = [{ field:'0.city', aggregate:'' }, { field:'0.total', aggregate:'SUM' }]
  q.orders = q.outputs.map((_,i) => ({ field:String(i), descending:true }))
  q.having = [condition('1',true)]
  removeOutput(q,0)
  expect(q.orders).toEqual([{ field:'0', descending:true }])
  expect(q.having).toEqual([condition('0',true)])
  removeOutput(q,0)
  expect(q.having).toEqual([])
  expect(q.orders).toEqual([])
})

it('reads PostgreSQL total costs and returns to sibling depth', () => {
  const steps = planSteps({ columns:['QUERY PLAN'], rows:[
    ['Hash Join  (cost=0.20..30.25 rows=90 width=4)'],
    ['  -> Seq Scan on orders'], ['  -> Hash'], ['       -> Seq Scan on customers']
  ] })
  expect(steps[0]).toMatchObject({ count:'90', cost:'30.25', branch:true, label:'Hash Join' })
  expect(steps.map(s => s.depth)).toEqual([0,1,1,2])
})

it('uses SQL Server parent IDs and MySQL JSON plan depths', () => {
  const sql = planSteps({ columns:['NodeId','Parent','EstimateRows','TotalSubtreeCost'],
    rows:[['2','0','5','1'],['7','2','4','0.25']] })
  expect(sql[1]).toMatchObject({ depth:1, count:'4', cost:'0.25' })
  const mysql = planSteps({ columns:['depth','table','rows','cost'], rows:[['2','customers','7','0']] })
  expect(mysql[0]).toMatchObject({ label:'customers', depth:2, cost:'0', count:'7' })
})

it('appends drag pairs, skips duplicates and remaps all keys', () => {
  const q = emptyQuery()
  q.tables = ['x','a','b'].map(name => ({name,schema:null,database:'db'}))
  q.joins = q.tables.slice(1).map(() => ({ kind:'LEFT', left:'', right:'' }))
  joinFields(q,'1.id','2.owner')
  joinFields(q,'2.tenant','1.tenant')
  joinFields(q,'1.tenant','2.tenant')
  removeTable(q,0)
  expect(q.joins).toEqual([{kind:'LEFT',left:'0.id',right:'1.owner',extra:[{left:'0.tenant',right:'1.tenant'}]}])
})
