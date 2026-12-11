import { useAuthStore } from '../stores/auth'

/**
 * v-perm="'device:create'"       —— 无权限时移除元素
 * v-perm.disable="'device:create'" —— 无权限时禁用元素（置灰）
 */
export const perm = {
  mounted(el: HTMLElement, binding: any) {
    const code: string = binding.value
    if (!code) return
    const store = useAuthStore()
    const allowed = store.perms.includes(code)
    if (allowed) return
    if (binding.modifiers?.disable) {
      el.setAttribute('disabled', 'true')
      el.classList.add('is-disabled')
      ;(el as any).disabled = true
      el.style.pointerEvents = 'none'
      el.style.opacity = '0.45'
      el.title = '无权限操作'
    } else {
      el.parentNode?.removeChild(el)
    }
  }
}
