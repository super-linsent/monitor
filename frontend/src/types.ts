export interface DiskUsage {
  mount: string
  total_mb: number
  used_mb: number
  percent: number
}

export interface Sample {
  ts: number
  cpu_percent: number
  mem_used_mb: number
  mem_total_mb: number
  swap_used_mb: number
  swap_total_mb: number
  load1: number
  load5: number
  load15: number
  rx_kbps: number
  tx_kbps: number
  disk_usage: DiskUsage[]
  uptime_secs: number
  os_pretty: string
  unsupported?: string[]
}

export interface IfaceInfo {
  name: string
  up: boolean
  mac: string
  addresses: string[]
}
