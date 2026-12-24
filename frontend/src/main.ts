import { createApp } from 'vue'
import { createPinia } from 'pinia'
import ElementPlus from 'element-plus'
import 'element-plus/dist/index.css'
import zhCn from 'element-plus/es/locale/lang/zh-cn'
import * as Icons from '@element-plus/icons-vue'
import App from './App.vue'
import router from './router'
import { perm } from './directives/perm'
import { useSettingsStore } from './stores/settings'

const app = createApp(App)
const pinia = createPinia()
app.use(pinia)
app.use(router)
app.use(ElementPlus, { locale: zhCn })
// 全局注册图标
for (const [name, comp] of Object.entries(Icons)) {
  app.component(name, comp as any)
}
// 按钮级权限指令
app.directive('perm', perm)

// 启动前拉取外观设置（站点名称 / 主题色），失败则使用默认值
const settings = useSettingsStore(pinia)
settings.load().finally(() => {
  app.mount('#app')
})
