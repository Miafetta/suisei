import { createApp } from 'vue'
import App from './App.vue'
import { desktopAvailable } from './protocol'
import './style.css'

if (desktopAvailable()) {
  document.addEventListener('contextmenu', event => event.preventDefault())
}

createApp(App).mount('#app')
