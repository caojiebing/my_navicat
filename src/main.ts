import { createApp } from 'vue'
import { createPinia } from 'pinia'
import App from './App.vue'
import './styles.css'

import { getCurrentWindow } from '@tauri-apps/api/window'
import { desktop } from './desktop'
import { failure } from './model'

if (desktop.available() && getCurrentWindow().label.startsWith('query-')) {
  void Promise.all([desktop.takeCopy(),import('./components/QueryWindow.vue')])
    .then(([copy,{default:component}]) => createApp(component,{copy}).use(createPinia()).mount('#app'))
    .catch(e=>{document.getElementById('app')!.textContent = failure(e).message})
} else createApp(App).use(createPinia()).mount('#app')
