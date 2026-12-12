import { expect, it } from 'vitest'
import { gridFile, readImport } from '../src/data-tools'
import { connectionFile, readConnections } from '../src/profile-files'
import { newDraft } from '../src/model'
import { readSheet } from 'read-excel-file/browser'

const data = {columns:['id','item','note'],rows:[['001','=1+2',null],['12345678901234567890','测试','x']]}
it('exports identifiers and formulas as text and reopens Excel',async()=>{
  const bytes = await gridFile(data,'xlsx')
  expect(await readSheet(bytes.buffer as ArrayBuffer)).toEqual([data.columns,...data.rows])
})
it('round trips JSON without silently overwriting duplicate columns',async()=>{
  const bytes = await gridFile(data,'json')
  const file = {name:'x.json',size:bytes.length,arrayBuffer:async()=>bytes.buffer} as File
  expect(await readImport(file)).toEqual(data)
  await expect(gridFile({...data,columns:['id','id','note']},'json')).rejects.toThrow()
})
it('does not carry identities, credentials or key paths between profiles',()=>{
  const c = {...newDraft('mysql').config,name:'demo',id:'private',password:'private',clientKey:'private',caCertificate:'private'}
  const text = connectionFile([c])
  expect(text).not.toContain('private')
  const input=JSON.parse(text)
  Object.assign(input.connections[0],{id:'private',clientKey:'private',password:'private'})
  expect(JSON.stringify(readConnections(JSON.stringify(input)))).not.toContain('private')
  input.connections[0].port=0
  expect(()=>readConnections(JSON.stringify(input))).toThrow()
})
