<script setup lang="ts">
import {
  ArrowDown, ArrowDownAZ, ArrowLeft, ArrowRight, ArrowUp, ArrowUpRight,
  Braces, Cable, Check, ChevronDown, ChevronRight, CircleAlert, CircleHelp, Clipboard,
  Clock3, Code2, Columns3, Copy, Database, Download, Eye, EyeOff, FileCode2,
  Filter, Folder, FolderOpen, HardDrive, Layers, Lightbulb, Link2, ListTree, LoaderCircle, Monitor,
  Moon, PanelRight, Pin, Pencil, Play, Plug, Plus, RefreshCw, Save, Search, Settings2, ShieldCheck, Star, Sun,
  Table2, Terminal, Trash2, Undo2, Redo2, Unplug, Upload, Users, X,
} from 'lucide-vue-next'

const icons = {
  ArrowDown, ArrowDownAZ, ArrowLeft, ArrowRight, ArrowUp, ArrowUpRight,
  Braces, Cable, Check, ChevronDown, ChevronRight, CircleAlert, CircleHelp, Clipboard,
  Clock3, Code2, Columns3, Copy, Database, Download, Eye, EyeOff, FileCode2,
  Filter, Folder, FolderOpen, HardDrive, Layers, Lightbulb, Link2, ListTree, LoaderCircle, Monitor,
  Moon, PanelRight, Pin, Pencil, Play, Plug, Plus, RefreshCw, Save, Search, Settings2, ShieldCheck, Star, Sun,
  Table2, Terminal, Trash2, Undo2, Redo2, Unplug, Upload, Users, X,
}
withDefaults(defineProps<{ name: string; size?: number }>(), { size: 16 })
</script>

<template>
  <component :is="icons[name as keyof typeof icons] || icons.CircleHelp" :size="size" :stroke-width="1.75"
    class="app-icon" aria-hidden="true" focusable="false" />
</template>
