<script setup lang="ts">
import { computed, ref } from 'vue'
import AppIcon from './AppIcon.vue'
import { useWorkspace } from '../workspace'
import { desktop } from '../desktop'
import { failure } from '../model'
import { diagram, type Rows } from '../schema-tools'

const props = defineProps<{ columns:Rows; links:Rows; search:string; scope:string }>()
type Point = { x:number; y:number }
const store = useWorkspace()
const moved = ref<Record<string,Point>>({...store.diagrams[props.scope]})
const zoom = ref(1)
const status = ref('')
const drawing = ref<SVGSVGElement>()
async function saveLayout() {
  store.diagrams[props.scope] = {...moved.value}
  await store.flushLibrary()
  status.value = store.libraryError || '布局已保存'
}
async function download() {
  if (!drawing.value) return
  const svg = drawing.value.cloneNode(true) as SVGSVGElement
  for (const t of layout.value) {
    const g = document.createElementNS(svg.namespaceURI,'g')
    g.setAttribute('transform','translate('+t.x+' '+t.y+')')
    const box = document.createElementNS(svg.namespaceURI,'rect')
    box.setAttribute('width','190')
    box.setAttribute('height',String(32+t.fields.length*24))
    box.setAttribute('fill','white')
    box.setAttribute('stroke','#859090')
    g.append(box)
    ;[t.label,...t.fields].forEach((name,i) => {
      const text = document.createElementNS(svg.namespaceURI,'text')
      text.setAttribute('x','8')
      text.setAttribute('y',String(21+i*24))
      text.setAttribute('font-size','13')
      if (!i) text.setAttribute('font-weight','bold')
      text.textContent = name
      g.append(text)
    })
    svg.append(g)
  }
  try { status.value = await desktop.saveDiagram(new XMLSerializer().serializeToString(svg)) ? '已导出' : '' }
  catch(e) { status.value = failure(e).message }
}
const graph = computed(() => diagram(props.columns,props.links,props.search))
const layout = computed(() => {
  const heights = [20,20,20]
  return graph.value.nodes.map((node,i) => {
    const lane = graph.value.nodes.length >= 3 ? [1,0,2][i%3] : i%3
    const point = moved.value[node.id] ?? {x:20+lane*238,y:heights[lane]}
    heights[lane] += 72 + node.fields.length*24
    return { ...node,...point }
  })
})
const lines = computed(() => {
  const positions = new Map(layout.value.map(t => [t.id,t]))
  return graph.value.edges.map(edge => {
    const a = positions.get(edge.from)!, b = positions.get(edge.to)!
    const overlap = Math.abs(a.x-b.x) < 220
    const x = a.x + (overlap || a.x < b.x ? 190 : 0)
    const end = b.x + (overlap || a.x > b.x ? 190 : 0)
    const y = a.y + 44 + 24*a.fields.indexOf(edge.field ?? '')
    const last = b.y + 44 + 24*b.fields.indexOf(edge.ref ?? '')
    const mid = overlap ? Math.max(x,end) + 20 : (x+end)/2
    const path = 'M'+x+' '+y+' H'+mid+' V'+last+' H'+end
    return {path,title:edge.key + ' · ' + a.label + '.' + edge.field + ' → ' + b.label + '.' + edge.ref}
  })
})
let drag: {id:string;dx:number;dy:number} | undefined
function begin(event:PointerEvent, node:Point & {id:string}) {
  if (event.button !== 0) return
  ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
  drag = { id:node.id,dx:event.clientX/zoom.value-node.x,dy:event.clientY/zoom.value-node.y }
}
function move(event:PointerEvent) {
  if (drag) status.value = ''
  if (drag) moved.value[drag.id] = {x:Math.max(4,event.clientX/zoom.value-drag.dx),y:Math.max(4,event.clientY/zoom.value-drag.dy)}
}
function keyMove(event:KeyboardEvent,node:Point & {id:string}) {
  const shift:Record<string,number[]> = {ArrowLeft:[-10,0],ArrowRight:[10,0],ArrowDown:[0,10],ArrowUp:[0,-10]}
  const step = shift[event.key]
  if (!step) return
  event.preventDefault()
  status.value = ''
  moved.value[node.id] = {x:Math.max(4,node.x+step[0]),y:Math.max(4,node.y+step[1])}
}
</script>
<template>
  <div class="canvas"><div class="drawing" :style="{zoom}">
    <div v-if="!layout.length" class="empty-rows">没有匹配的表</div>
    <svg ref="drawing" :width="Math.max(1,...layout.map(t=>t.x+230))" :height="Math.max(1,...layout.map(t=>t.y+56+t.fields.length*24))">
      <defs><marker id="fk-tip" orient="auto" markerWidth="7" markerHeight="7" refX="7" refY="3"><path d="M0 0 L7 3 L0 6 Z" fill="currentColor"/></marker></defs>
      <path v-for="(line,i) in lines" :key="i" :d="line.path" fill="none" stroke="currentColor" stroke-width="1.5" marker-end="url(#fk-tip)"><title>{{ line.title }}</title></path>
    </svg>
    <section v-for="t in layout" :key="t.id" :style="{left:t.x+'px',top:t.y+'px'}">
      <button :title="t.label" @pointerdown="begin($event,t)" @pointermove="move" @lostpointercapture="drag=undefined" @keydown="keyMove($event,t)">{{ t.label }}</button>
      <div v-for="f in t.fields" :key="f" :title="f">{{ f }}</div>
    </section>
  </div></div>
  <div class="object-actions"><span class="muted">{{ layout.length }} 张表 · {{ lines.length }} 对关联字段{{ graph.total > 60 ? ' · 仅显示前 60 张，请搜索缩小范围' : '' }}</span>
    <span role="status">{{ status }}</span><span class="spacer"></span>
    <select v-model="zoom" aria-label="缩放"><option v-for="z in [0.5,0.75,1,1.25,1.5,2]" :key="z" :value="z">{{ z*100 }}%</option></select>
    <button class="toolbar-button" @click="moved={}; status=''">自动排列</button>
    <button class="icon-button" aria-label="保存布局" title="保存布局" @click="saveLayout"><AppIcon name="Save" /></button>
    <button class="icon-button" aria-label="导出 SVG" title="导出 SVG" :disabled="!layout.length" @click="download"><AppIcon name="Download" /></button>
  </div>
</template>
<style scoped>
.drawing { position:relative; width:max-content; }
.canvas { position:relative; overflow:auto; flex:1; background:var(--page); border:1px solid var(--line); }
section { position:absolute; width:190px; border:1px solid var(--line-deep); background:var(--panel); border-radius:var(--radius); overflow:hidden; }
section > * { width:100%; display:block; padding:0 9px; height:24px; line-height:24px; text-align:left; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; }
section > button { border:0; background:var(--chrome); color:var(--button-fg); height:32px; font-weight:600; cursor:grab; touch-action:none; }
button:active { cursor:grabbing; }
button:focus-visible { outline-offset:-2px; }
</style>
