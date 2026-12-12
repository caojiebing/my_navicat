<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import type { Source } from '../data-tools'
import { planSteps } from '../plan-steps'
import AppIcon from './AppIcon.vue'

const props = defineProps<{ data: Source }>()
const folded = ref(new Set<number>())
const costs = ref(true)
const nodes = computed(() => planSteps(props.data))
const available = computed(() => nodes.value.some(n => n.cost !== undefined))
const byCost = computed(() => available.value && costs.value)
const maximum = computed(() => Math.max(0, ...nodes.value.map(n => Number(byCost.value ? n.cost : n.count) || 0)))
const shown = computed(() => {
  let hidden = Infinity
  return nodes.value.filter(n => {
    if (n.depth > hidden) return false
    hidden = folded.value.has(n.index) ? n.depth : Infinity
    return true
  })
})
watch(() => props.data, () => { folded.value.clear() })
function toggle(i: number) {
  if (!folded.value.delete(i)) folded.value.add(i)
}
</script>
<template>
  <div class="object-scroll plan" tabindex="0" aria-label="执行计划图">
    <div class="step heading">
      <strong>执行节点</strong>
      <button class="toolbar-button" :aria-pressed="!byCost" @click="costs = false">估算行数</button>
      <button v-if="available" class="toolbar-button" :aria-pressed="byCost" title="同一计划内按最大估算成本绘制，父子成本不可相加" @click="costs = true">估算成本</button>
    </div>
    <div v-for="node in shown" :key="node.index" class="step" :title="node.detail">
      <div class="op" :style="{ paddingLeft: Math.min(node.depth,12) * 14 + 'px' }">
        <button v-if="node.branch" class="icon-button" :aria-label="node.label" :aria-expanded="!folded.has(node.index)" @click="toggle(node.index)">
          <AppIcon :name="folded.has(node.index) ? 'ChevronRight' : 'ChevronDown'" />
        </button>
        <span v-else class="leaf">{{ node.depth ? '└' : '·' }}</span>
        <span>{{ node.label }}</span>
      </div>
      <span class="metric"><i v-if="!byCost && maximum" :style="{width: 100 * Number(node.count || 0) / maximum + '%'}"></i>{{ node.count ?? '—' }}</span>
      <span v-if="available" class="metric"><i v-if="byCost && maximum" :style="{width: 100 * Number(node.cost || 0) / maximum + '%'}"></i>{{ node.cost ?? '—' }}</span>
    </div>
  </div>
</template>
<style scoped>
.step { display: grid; grid-template-columns: minmax(0,1fr) 96px 96px; align-items: center; gap: 8px; min-height: 32px; padding: 3px 12px; border-bottom: 1px solid var(--line); overflow-wrap: anywhere; }
.heading { position: sticky; top: 0; z-index: 1; background: var(--chrome); }
.heading button { justify-self: end; }
.op { display: flex; align-items: center; min-width: 0; }
.leaf { flex: 0 0 var(--control); text-align: center; }
.metric { position: relative; text-align: right; font-variant-numeric: tabular-nums; }
.metric i { position: absolute; bottom: -4px; left: 0; height: 3px; background: var(--accent); }
</style>
