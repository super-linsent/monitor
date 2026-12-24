import http from './http'
export { wsUrl } from './http'

/** 认证 */
export const login = (data: { username: string; password: string }) =>
  http.post('/auth/login', data)
export const profile = () => http.get('/auth/profile')
export const changeMyPassword = (data: { old_password: string; new_password: string }) =>
  http.put('/auth/password', data)

/** 用户/角色 */
export const listUsers = () => http.get('/users')
export const createUser = (data: any) => http.post('/users', data)
export const updateUser = (id: number, data: any) => http.put(`/users/${id}`, data)
export const deleteUser = (id: number) => http.delete(`/users/${id}`)
export const resetPassword = (id: number, password: string) =>
  http.put(`/users/${id}/password`, { password })
export const listRoles = () => http.get('/roles')
export const createRole = (data: any) => http.post('/roles', data)
export const updateRole = (id: number, data: any) => http.put(`/roles/${id}`, data)
export const deleteRole = (id: number) => http.delete(`/roles/${id}`)
export const permissionTree = () => http.get('/permissions/tree')
export const assignRolePerms = (roleId: number, ids: number[]) =>
  http.put(`/roles/${roleId}/permissions`, { permission_ids: ids })

/** 菜单管理（后门，仅 admin 角色可用） */
export const listBackMenus = () => http.get('/back/menus')
export const listBackMenuParents = () => http.get('/back/menus/parents')
export const createBackMenu = (data: any) => http.post('/back/menus', data)
export const updateBackMenu = (id: number, data: any) => http.put(`/back/menus/${id}`, data)
export const deleteBackMenu = (id: number) => http.delete(`/back/menus/${id}`)
export const setBackMenuStatus = (id: number, status: number) =>
  http.put(`/back/menus/${id}/status`, { status })
export const moveBackMenu = (id: number, direction: 'up' | 'down') =>
  http.put(`/back/menus/${id}/move`, { direction })
export const batchBackMenuStatus = (ids: number[], status: number) =>
  http.put('/back/menus/status/batch', { ids, status })

/** 外观设置（站点名称 / 登录页标题 / 主题配色） */
export const getPublicSettings = () => http.get('/settings/public')
export const getSettings = () => http.get('/back/settings')
export const saveSettings = (settings: Record<string, string>) =>
  http.put('/back/settings', { settings })

/** 设备 */
export const listDevices = (params?: any) => http.get('/devices', { params })
export const createDevice = (data: any) => http.post('/devices', data)
export const updateDevice = (id: number, data: any) => http.put(`/devices/${id}`, data)
export const deleteDevice = (id: number) => http.delete(`/devices/${id}`)
export const getCredential = (id: number) => http.get(`/devices/${id}/credential`)
export const saveCredential = (id: number, data: any) => http.put(`/devices/${id}/credential`, data)
export const setOsType = (id: number, os_type: string) =>
  http.patch(`/devices/${id}/os-type`, { os_type })
export const setProbePorts = (id: number, ports: number[]) =>
  http.put(`/devices/${id}/ports`, { ports })
export const getProbePorts = (id: number) => http.get(`/devices/${id}/ports`)
/** SNMP OID 模板 */
export const listSnmpTemplates = () => http.get('/snmp-templates')
export const createSnmpTemplate = (data: any) => http.post('/snmp-templates', data)
export const updateSnmpTemplate = (id: number, data: any) => http.put(`/snmp-templates/${id}`, data)
export const deleteSnmpTemplate = (id: number) => http.delete(`/snmp-templates/${id}`)
export const metricsHistory = (id: number, seconds: number) =>
  http.get(`/devices/${id}/metrics/history`, { params: { seconds } })

/** 网络 */
export const probeNetwork = (device_ids?: number[]) =>
  http.post('/network/probe', { device_ids })
export const groupView = () => http.get('/network/groups')
export const getInterfaces = (deviceId: number) =>
  http.get(`/network/interfaces/${deviceId}`)
/** 本机（监控系统部署机）IP 管理 —— 仅 Linux 部署时执行生效 */
export const getLocalNetwork = () => http.get('/network/local')
export const listLocalIpConfigs = () => http.get('/network/local/ip-configs')
export const addLocalIpConfig = (data: any) =>
  http.post('/network/local/ip-configs', data)
export const deleteLocalIpConfig = (configId: number, alsoRemove: boolean) =>
  http.delete(`/network/local/ip-configs/${configId}`, { data: { also_remove_from_host: alsoRemove } })
export const applyLocalIpConfig = (configId: number) =>
  http.post(`/network/local/ip-configs/${configId}/apply`)
export const reloadLocalIpConfigs = () => http.post('/network/local/reload')

/** AI */
export const getAiConfig = () => http.get('/ai/config')
export const setAiConfig = (data: any) => http.post('/ai/config', data)
export const createAiSession = (device_id: number, mode: string) =>
  http.post('/ai/sessions', { device_id, mode })
export const listAiSessions = () => http.get('/ai/sessions')
export const getAiMessages = (id: number) => http.get(`/ai/sessions/${id}/messages`)
export const endAiSession = (id: number) => http.post(`/ai/sessions/${id}/end`)

/** 审计 */
export const listAudit = (params: any) => http.get('/audit', { params })
