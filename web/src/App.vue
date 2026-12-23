<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted, watch, defineAsyncComponent } from 'vue'
import { ElMessage as toast, ElMessageBox } from 'element-plus'
import QRCode from 'qrcode'
import {
  LayoutDashboard,
  Server,
  Network,
  Route,
  Users,
  SlidersHorizontal,
  Rss,
  Wallet,
  Layers,
  ScrollText,
  Settings,
  Plus,
  Sun,
  Moon,
  PanelLeft,
  LogOut,
  ChevronRight,
  ChevronDown,
  RefreshCw,
  Check,
  Search,
  Copy,
  Download,
  QrCode,
  ArrowUpRight,
  ShieldCheck,
  X,
  Activity,
  ArrowDownUp,
  TriangleAlert,
  ArrowRight,
  Boxes,
  Dot,
  Terminal,
  CheckCircle2,
  MoreHorizontal,
  ClipboardList,
  Radio,
} from 'lucide-vue-next'
const Trend = defineAsyncComponent(() => import('./Trend.vue'))
const menus = [
  '仪表盘',
  '服务器管理',
  '节点管理',
  'SOCKS5 落地',
  '配置模板',
  '订阅管理',
  '财务统计',
  '任务中心',
  '日志中心',
  '系统设置',
]
const icons = [
  LayoutDashboard,
  Server,
  Network,
  Route,
  SlidersHorizontal,
  Rss,
  Wallet,
  Layers,
  ScrollText,
  Settings,
]
const titles: any = {
  server: '添加服务器',
  ticket: '安装与迁移命令',
  'rotate-ticket': '重置安装命令',
  ssh: 'SSH 自动安装',
  create: '批量创建节点',
  edit: '编辑节点',
  renew: '续费',
  assign: '加入订阅',
  subscription: '订阅分组',
  socks: 'SOCKS5 落地',
  'import-socks': '批量导入 SOCKS5 落地',
  'check-exits': '批量检测落地',
  'bind-exit': '更换落地',
  'remove-socks': '删除落地',
  template: '配置模板',
  ledger: '登记收支',
  password: '修改密码',
  account: '新增员工',
  totp: '两步验证',
  job: '任务详情',
  qr: '二维码',
  rotate: '重置',
  enable: '启用',
  disable: '停用',
  delete: '删除',
  reset: '清空流量',
  keys: '重置密钥',
  uuid: '重置 UUID',
  retry: '重试失败项',
  'rotate-sub': '重置订阅',
  'remove-subscription': '删除订阅',
  'remove-template': '删除模板',
  'remove-account': '删除账号',
  backup: '立即备份',
  recheck: '重新检查',
  pin: '检查指纹',
}
const data = ref<any>(),
  page = ref(0),
  dark = ref(localStorage.theme === 'dark'),
  menu = ref(false),
  ready = ref(false),
  busy = ref(false),
  sid = ref(''),
  selected = ref<string[]>([]),
  filter = ref(''),
  search = ref(''),
  modal = ref(''),
  form = ref<any>({}),
  ports = ref<number[]>([]),
  qr = ref(''),
  cmd = ref(''),
  batchId = ref(''),
  auth = ref({ user: 'admin', password: '', code: '' }),
  error = ref(''),
  offline = ref(false)
const servers = computed<any[]>(() => data.value?.servers || [])
const server = computed<any>(() => servers.value.find((s) => s.id === sid.value))
const lines = computed<any[]>(() => data.value?.lines || [])
const exits = computed<any[]>(() => data.value?.exits || [])
const exitPicked = ref<string[]>([])
const exitFilter = ref('')
const allocation = ref<{ ids: string[]; names: string[]; digest: string }>()
const healthLabels: Record<string, string> = {
  passed: '可用',
  failed: '未通过',
  timeout: '超时',
  unknown: '未检测',
  checking: '检测中',
}
function health(e: any) {
  return e.checking ? 'checking' : e.health?.status || 'unknown'
}
const testing = computed(() => exits.value.filter((e) => e.checking).length)
const exitRows = computed(() =>
  exits.value.filter(
    (e) =>
      !exitFilter.value ||
      (exitFilter.value === 'free' ? !e.count : health(e) === exitFilter.value),
  ),
)
const selectedExits = computed(() => exits.value.filter((e) => exitPicked.value.includes(e.id)))
const available = (e: any, passedOnly = false) =>
  !e.count && (health(e) === 'passed' || (!passedOnly && health(e) === 'unknown'))
const availablePicked = computed(() => selectedExits.value.filter((e) => available(e)))
const availableCount = computed(
  () =>
    exits.value.filter(
      (e) =>
        (!form.value.exit_pool?.length || form.value.exit_pool.includes(e.id)) &&
        available(e, form.value.passed_only),
    ).length,
)
const importedCount = computed(
  () => (form.value.entries || '').split('\n').filter((row: string) => row.trim()).length,
)
watch([sid, exitFilter], () => {
  exitPicked.value = []
})
function createFromExits() {
  const pool = availablePicked.value.map((e) => e.id)
  go(2)
  open('create', { exit_id: '__unique', exit_pool: pool, count: Math.min(pool.length, 100) })
}
async function checkExits(ids: string[]) {
  await guard(async () => {
    const r = await api('check-exits', { ids })
    await load()
    toast.success('已提交 ' + r.count + ' 个落地，检测结果将自动更新')
  })
}
async function readEntries(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  if (file.size > 512 * 1024) {
    toast.error('文件不能超过 512 KiB')
    return
  }
  const draft = form.value
  try {
    draft.entries = await file.text()
  } catch {
    toast.error('无法读取文件，请直接粘贴')
  }
}
const resume = ref<{ kind: string; fields: any }>()
function exitName(id: string) {
  return id ? exits.value.find((e) => e.id === id)?.name || '落地不可用' : '服务器直连'
}
const shown = computed(() =>
  lines.value.filter(
    (l) =>
      (!filter.value || l.status === filter.value) &&
      [l.name, l.port, l.note, exitName(l.exit_id)]
        .join(' ')
        .toLowerCase()
        .includes(search.value.trim().toLowerCase()),
  ),
)
const checked = computed(() => shown.value.filter((l) => selected.value.includes(l.id)))
const alerts = computed(() =>
  servers.value.flatMap((s) =>
    [
      ...(!s.online ? [{ name: s.name, message: s.registered ? '心跳中断' : '等待安装' }] : []),
      ...(s.error || s.disk >= 90
        ? [{ name: s.name, message: s.error || '磁盘使用超过 90%' }]
        : []),
      ...s.alerts.map((a) => ({ ...a, name: s.name + ' / ' + a.name })),
    ].map((a) => ({ ...a, id: s.id })),
  ),
)
const stats = computed(() => [
  {
    title: '在线服务器',
    value: servers.value.filter((s) => s.online).length + ' / ' + servers.value.length,
    icon: Server,
  },
  { title: '节点总数', value: sum(servers.value, 'count'), icon: Network },
  { title: '在线用户', value: sum(servers.value, 'users'), icon: Users },
  { title: '当前累计流量', value: bytes(sum(servers.value, 'used')), icon: ArrowDownUp },
])
const subscriptions = computed<any[]>(() => data.value?.customers || [])
const jobs = computed(() => [...data.value.jobs].sort((a, b) => b.job.at - a.job.at))
const currentJob = computed(() => jobs.value.find((j) => j.job.id === batchId.value)?.job)
const cash = computed(() => [
  sum(
    data.value.ledger.filter((l) => l.amount > 0),
    'amount',
  ),
  -sum(
    data.value.ledger.filter((l) => l.amount < 0),
    'amount',
  ),
  sum(data.value.ledger, 'amount'),
])
function sum(list: any[], key: string) {
  return list.reduce((n, x) => n + x[key], 0)
}
function bytes(n: number) {
  if (!n) return '0 B'
  const i = Math.min(Math.floor(Math.log(n) / Math.log(1024)), 5)
  return +(n / 1024 ** i).toFixed(2) + ' ' + ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'][i]
}
function date(n: number, short = false) {
  return n ? new Date(n * 1000).toLocaleString('sv-SE').slice(0, short ? 10 : 16) : '—'
}
function money(n: number) {
  return '¥' + (n / 100).toFixed(2)
}
function go(i: number) {
  page.value = i
  menu.value = false
  selected.value = []
  exitPicked.value = []
  exitFilter.value = ''
  search.value = ''
  filter.value = ''
  window.scrollTo(0, 0)
}
async function request(path: string, body?: any) {
  const res = await fetch('/api/v1/' + path, {
    method: body ? 'POST' : 'GET',
    headers: { 'Content-Type': 'application/json', 'X-NodeProxy': '1' },
    body: JSON.stringify(body),
  })
  if (res.status === 401) {
    data.value = null
    close()
    return
  }
  const text = await res.text()
  let result: any
  try {
    result = JSON.parse(text)
  } catch {
    throw Error('请核对表单参数及服务器状态')
  }
  if (!res.ok) throw Error(result.error || '请求失败')
  return result
}
let tick: any,
  seq = 0
async function load(s = sid.value) {
  const n = ++seq
  try {
    const d = await request('state?server=' + encodeURIComponent(s))
    if (d && seq === n) {
      if (d.selected !== sid.value) selected.value = []
      sid.value = d.selected || ''
      data.value = d
      exitPicked.value = exitPicked.value.filter((id) => d.exits?.some((e: any) => e.id === id))
      offline.value = false
    }
  } catch (e: any) {
    offline.value = true
    if (!data.value) error.value = e.message
  } finally {
    ready.value = true
  }
}
async function login() {
  await guard(async () => {
    await request('login', auth.value)
    auth.value.password = ''
    auth.value.code = ''
    await load()
  })
}
async function logout() {
  await request('logout', {})
  data.value = null
  sid.value = ''
  go(0)
}
onMounted(async () => {
  await load()
  tick = setInterval(() => {
    if (data.value && !busy.value && !document.hidden) load()
  }, 5000)
})
onUnmounted(() => clearInterval(tick))
watch(
  dark,
  (v) => {
    document.documentElement.classList.toggle('dark', v)
    localStorage.theme = v ? 'dark' : 'light'
  },
  { immediate: true },
)
watch([filter, search], () => (selected.value = []))
function api(op: string, fields: any = {}) {
  return request('action', { rid: crypto.randomUUID(), server: sid.value, ...fields, op })
}
async function guard(task: () => Promise<void>) {
  if (busy.value) return
  busy.value = true
  error.value = ''
  try {
    await task()
  } catch (e: any) {
    error.value = e.message
    toast.error(e.message || '操作失败')
  } finally {
    busy.value = false
  }
}
function close() {
  resume.value = undefined
  modal.value = ''
  form.value = {}
  ports.value = []
  allocation.value = undefined
  cmd.value = ''
  qr.value = ''
  error.value = ''
}
function addExit() {
  resume.value = { kind: modal.value, fields: form.value }
  modal.value = 'socks'
  error.value = ''
  form.value = { name: '', host: '', port: 1080, user: '', password: '' }
}
function dismiss(exitId?: string) {
  const previous = resume.value
  close()
  if (previous) {
    modal.value = previous.kind
    form.value = previous.fields
    if (exitId) form.value.exit_id = exitId
  }
}
function open(kind: string, row: any = {}) {
  close()
  modal.value = kind
  form.value = {
    lo: 20000,
    hi: 29999,
    connect_domain: '',
    start: server.value?.lo,
    count: 10,
    days: kind === 'renew' ? 30 : 0,
    site: '',
    site_port: 443,
    monthly: false,
    exit_id: kind === 'bind-exit' ? '__choose' : '',
    passed_only: false,
    exit_pool: [],
    customer: '',
    price: 0,
    name: kind === 'create' ? server.value?.name : '',
    note: '',
    port: kind === 'socks' ? 1080 : 22,
    user: kind === 'socks' ? '' : 'root',
    ...row,
    gb: (row.quota || 0) / 2 ** 30,
    yuan: (row.price || 0) / 100,
    expiresAt: row.expires ? date(row.expires).replace(' ', 'T') : '',
    ids: row.ids || [...selected.value],
    rid: crypto.randomUUID(),
  }
}
async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text)
    toast.success('已复制')
  } catch {
    toast.error('剪贴板不可用，请使用 HTTPS')
  }
}
async function showQr(label: string, link: string) {
  open('qr', { name: label, link })
  qr.value = await QRCode.toDataURL(link, { width: 380, margin: 2 })
}
async function ticket() {
  await guard(async () => {
    open('ticket')
    cmd.value = (await api('ticket')).command
  })
}
async function rotateTicket() {
  try {
    await ElMessageBox.confirm(
      '原命令将立即失效，未完成的迁移会取消。当前已接入的服务器会继续运行。',
      '重置安装命令',
      {
        confirmButtonText: '重置并显示新命令',
        cancelButtonText: '取消',
        type: 'warning',
      },
    )
  } catch {
    return
  }
  await guard(async () => {
    cmd.value = (await api('rotate-ticket')).command
    toast.success('已重置，请重新保存命令')
    await load()
  })
}
async function checkDomain() {
  await guard(async () => {
    const { ip } = await api('domain-check')
    toast.success('主控解析结果与服务器 IP 一致 · ' + ip)
  })
}
async function totp() {
  await guard(async () => {
    open('totp')
    if (!data.value.otp) {
      const r = await api('totp-start')
      form.value.secret = r.secret
      qr.value = await QRCode.toDataURL(r.url, { margin: 2, width: 240 })
    }
  })
}
async function pin() {
  await guard(async () => {
    form.value.pin = (await api('pin', { port: form.value.port })).pin
  })
}
function applyTemplate(v: string) {
  const t = data.value.templates.find((x) => x.name === v)
  if (t) {
    Object.assign(form.value, {
      site: t.site,
      site_port: t.site_port,
      monthly: t.monthly,
      gb: t.quota / 2 ** 30,
      days: t.days,
      yuan: t.price / 100,
    })
  }
}
function fields() {
  const f = { ...form.value }
  if (modal.value === 'import-socks') return { name: f.name, entries: f.entries }
  if (modal.value === 'create' && f.exit_id === '__unique') {
    f.one_to_one = true
    f.exit_id = ''
    f.exit_plan = ports.value.length ? allocation.value?.digest : ''
  } else {
    delete f.passed_only
    delete f.exit_pool
  }
  if (modal.value === 'assign' && f.customer === '__remove') f.customer = ''
  if (modal.value === 'socks') {
    const { id, name, host, port, user, password } = f
    return { id, name, host, port, user, password }
  }
  f.quota = Math.round(f.gb * 2 ** 30)
  f.price = Math.round(f.yuan * 100)
  f.expires = f.expiresAt ? Math.round(new Date(f.expiresAt).getTime() / 1000) : 0
  if (modal.value === 'server') f.server = f.id || ''
  return f
}
async function submit() {
  await guard(async () => {
    const op = modal.value,
      f = fields()
    if (
      op === 'server' &&
      f.id &&
      f.count &&
      (f.connect_domain.trim().toLowerCase() || f.host) !==
        (server.value.connect_domain || server.value.host)
    ) {
      try {
        await ElMessageBox.confirm(
          '连接地址将改变。已发出的二维码不会自动更新，需要重新导入或刷新订阅。',
          '确认更换连接地址',
          { confirmButtonText: '保存', cancelButtonText: '取消', type: 'warning' },
        )
      } catch {
        return
      }
    }
    if (op === 'create' && !ports.value.length) {
      const result = await api('preview', f)
      allocation.value = result.allocation
      ports.value = result.ports
      return
    }
    const result = await api(op, { ...f, ports: ports.value })
    if (!result) return
    if (op === 'import-socks') {
      close()
      exitFilter.value = ''
      await load()
      exitPicked.value = result.ids
      toast.success('已导入 ' + result.ids.length + ' 条，跳过重复 ' + result.skipped + ' 条')
      return
    }
    if (op === 'socks' && resume.value) {
      await load()
      dismiss(result.id)
      toast.success('已保存并选中落地')
      return
    }
    close()
    await load(op === 'server' ? result.id : sid.value)
    selected.value = []
    if (op === 'create') {
      batchId.value = result.job
      open('job')
    } else if (op === 'password') {
      data.value = null
      go(0)
    }
    toast.success(op === 'ssh' ? '已提交安装任务' : '保存成功')
  })
}
async function act(op: string, params: any = {}, confirm = true) {
  if (confirm) {
    try {
      await ElMessageBox.confirm(
        '请确认' +
          (titles[op] || op) +
          (params.ids ? '选中的 ' + params.ids.length + ' 条节点' : '') +
          '。' +
          (['keys', 'uuid', 'rotate-sub'].includes(op) ? '原链接将失效。' : ''),
        '确认操作',
        { confirmButtonText: '确认', cancelButtonText: '取消', type: 'warning' },
      )
    } catch {
      return
    }
  }
  await guard(async () => {
    const r = await api(op, params)
    selected.value = []
    await load()
    toast.success(r?.file ? '已备份到服务器 ' + r.file : '操作成功')
  })
}
function batch(op: string) {
  if (!op) return
  if (['renew', 'assign', 'bind-exit'].includes(op)) open(op)
  else act(op, { ids: selected.value })
}
function download() {
  const quote = (v: any) => {
    let s = String(v)
    if (/^[=+@\-\s]/.test(s)) s = "'" + s
    return '"' + s.replaceAll('"', '""') + '"'
  }
  const rows = [
    ['节点', '端口', '落地', '状态', '流量', '到期', '链接'],
    ...checked.value.map((l) => [
      l.name,
      l.port,
      exitName(l.exit_id),
      l.status,
      bytes(l.up + l.down),
      l.expires ? date(l.expires) : '永久',
      l.link,
    ]),
  ]
  const a = document.createElement('a')
  a.href = URL.createObjectURL(
    new Blob(['\uFEFF' + rows.map((r) => r.map(quote).join(',')).join('\r\n')], {
      type: 'text/csv',
    }),
  )
  a.download = 'NodeProxy.csv'
  a.click()
  URL.revokeObjectURL(a.href)
}
async function selectServer(id: string, next = page.value) {
  go(next)
  await load(id)
}
function all() {
  selected.value = checked.value.length === shown.value.length ? [] : shown.value.map((l) => l.id)
}
function showJob(j: any) {
  batchId.value = j.id
  open('job')
}
function stateClass(t: string) {
  return ['正常', '成功', '已删除'].includes(t)
    ? 'ok'
    : t === '失败' || t === '流量耗尽' || t === '已到期'
      ? 'bad'
      : ''
}
</script>
<template>
  <div v-if="!ready" class="loading">NodeProxy</div>
  <div v-else-if="!data" class="login">
    <div class="login-visual">
      <div class="brand"><Boxes />NodeProxy</div>
      <div class="orb">
        <div></div>
        <div></div>
        <div></div>
        <Network />
      </div>
      <div>
        <h1>节点与服务器管理</h1>
        <p>VLESS &nbsp; / &nbsp; TCP &nbsp; / &nbsp; REALITY</p>
      </div>
    </div>
    <form @submit.prevent="login">
      <div class="mark"><Boxes /> NodeProxy</div>
      <h1>登录管理中心</h1>
      <p>使用管理员或员工账号登录</p>
      <label>账号<input required autocomplete="username" v-model="auth.user" /></label>
      <label
        >密码<input
          required
          type="password"
          placeholder="请输入密码"
          autocomplete="current-password"
          v-model="auth.password"
      /></label>
      <label
        >动态验证码<input
          placeholder="未开启两步验证时留空"
          v-model="auth.code"
          inputmode="numeric"
          autocomplete="one-time-code"
      /></label>
      <div class="danger" v-if="error">{{ error }}</div>
      <button class="primary" :disabled="busy">登录 <ArrowRight /></button>
    </form>
  </div>
  <div v-else class="shell">
    <div class="shade mobile" v-if="menu" @click="menu = false"></div>
    <aside :class="{ show: menu }">
      <div class="brand"><Boxes />NodeProxy</div>
      <nav>
        <template v-for="(name, i) in menus" :key="name">
          <small v-if="[0, 3, 7].includes(i)">{{
            i === 0 ? '资源管理' : i === 3 ? '运营管理' : '系统管理'
          }}</small>
          <button v-if="i !== 6 || data.admin" :class="{ active: i === page }" @click="go(i)">
            <component :is="icons[i]" />{{ name }}<b v-if="i === 2">{{ stats[1].value }}</b>
          </button>
        </template>
      </nav>
      <div class="staff">
        <span class="avatar">{{ data.user[0].toUpperCase() }}</span>
        <div>
          <strong>{{ data.user }}</strong
          ><small>{{ data.admin ? '管理员' : '运营员工' }}</small>
        </div>
        <button class="icon" @click="logout" title="退出登录"><LogOut /></button>
      </div>
    </aside>
    <div class="work">
      <header>
        <button class="mobile icon" @click="menu = true"><PanelLeft /></button><span>管理中心</span
        ><ChevronRight /><strong>{{ menus[page] }}</strong>
        <div class="fill"></div>
        <span class="badge" :class="{ ok: !offline, bad: offline }">{{
          offline ? '主控连接中断' : '主控在线'
        }}</span
        ><button class="icon" title="刷新" @click="load()"><RefreshCw /></button
        ><button class="icon" title="切换主题" @click="dark = !dark">
          <Sun v-if="dark" /><Moon v-else />
        </button>
      </header>
      <main>
        <div class="heading">
          <h1>{{ menus[page] }}</h1>
          <div class="fill"></div>
          <select
            v-if="[1, 2, 3].includes(page) && server"
            class="switcher"
            :value="sid"
            @change="selectServer(($event.target as HTMLSelectElement).value)"
          >
            <option v-for="s in servers" :value="s.id">{{ s.name }} · {{ s.host }}</option>
          </select>
          <button v-if="page <= 1 && data.admin" class="primary" @click="open('server')">
            <Plus />添加服务器
          </button>
          <button
            v-if="page === 2"
            class="primary"
            :disabled="!server?.online || !!server?.error"
            @click="open('create')"
          >
            <Plus />批量创建节点
          </button>
          <template v-if="page === 3 && server && data.admin">
            <button @click="open('socks')"><Plus />添加落地</button>
            <button class="primary" @click="open('import-socks', { name: '落地', entries: '' })">
              <Layers />批量导入
            </button>
          </template>
          <button v-if="page === 5" class="primary" @click="open('subscription')">
            <Plus />新建订阅
          </button>
          <button v-if="page === 4" class="primary" @click="open('template')">
            <Plus />新建模板
          </button>
          <button v-if="page === 6" class="primary" @click="open('ledger')">
            <Plus />登记收支
          </button>
        </div>
        <template v-if="page === 0">
          <div class="grid stats">
            <article v-for="(s, i) in stats">
              <div>
                <p>{{ s.title }}</p>
                <strong>{{ s.value }}</strong>
              </div>
              <span class="tile"><component :is="s.icon" /></span>
            </article>
          </div>
          <div class="grid split">
            <article>
              <h3>流量趋势 <small>最近 24 小时 · MiB</small></h3>
              <Trend :servers="servers" />
              <div class="over" v-if="!servers.some((s) => s.trend.length > 1)">
                等待第二次流量采样
              </div>
            </article>
            <article>
              <h3>
                待处理提醒 <small>{{ alerts.length }} 项</small>
              </h3>
              <div class="scroll" v-if="alerts.length">
                <button class="row" v-for="a in alerts" @click="selectServer(a.id, 2)">
                  <TriangleAlert class="warn" /><span
                    >{{ a.name }}<small>{{ a.message }}</small></span
                  ><ChevronRight />
                </button>
              </div>
              <div v-else class="empty"><CheckCircle2 />暂无待处理提醒</div>
            </article>
          </div>
        </template>
        <article v-if="page === 0 || page === 1">
          <h3>
            服务器列表 <small>{{ servers.length }} 台</small
            ><button class="text" v-if="page === 0" @click="go(1)">
              管理服务器 <ArrowUpRight />
            </button>
          </h3>
          <div class="table" v-if="servers.length">
            <table>
              <thead>
                <tr>
                  <th>服务器</th>
                  <th>分组</th>
                  <th>状态</th>
                  <th>节点数</th>
                  <th>CPU</th>
                  <th>内存</th>
                  <th>磁盘</th>
                  <th>累计流量</th>
                  <th>操作</th>
                </tr>
              </thead>
              <tbody>
                <tr
                  v-for="s in servers"
                  :class="{ current: s.id === sid && page === 1 }"
                  @click="selectServer(s.id, page === 0 ? 2 : 1)"
                >
                  <td>
                    <strong>{{ s.name }}</strong
                    ><small>{{ s.host }}</small
                    ><small v-if="s.connect_domain">{{ s.connect_domain }}</small>
                  </td>
                  <td>{{ s.group || '—' }}</td>
                  <td>
                    <span class="badge" :class="{ ok: s.online && !s.error, bad: s.error }">{{
                      s.online ? (s.error ? '异常' : '在线') : s.registered ? '离线' : '待安装'
                    }}</span>
                  </td>
                  <td>{{ s.count }}</td>
                  <td v-for="metric in ['cpu', 'ram', 'disk']">
                    {{ s.online ? Math.round(s[metric]) + '%' : '—'
                    }}<progress v-if="s.online" :value="s[metric]" max="100" />
                  </td>
                  <td>{{ bytes(s.used) }}</td>
                  <td>
                    <button class="text" @click.stop="selectServer(s.id, s.registered ? 2 : 1)">
                      {{ s.registered ? '节点管理' : '前往安装' }} <ChevronRight />
                    </button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
          <div v-else class="empty"><Server />暂无服务器，请先添加一台新机器</div>
        </article>
        <article v-if="page === 1 && server">
          <h3>
            {{ server.name }} <small>{{ server.host }}</small
            ><button v-if="data.admin" class="text" @click="open('server', server)">
              编辑资料
            </button>
          </h3>
          <div class="pad">
            <p>
              端口区间　{{ server.lo }} – {{ server.hi }}　 ·　 最近心跳　{{ date(server.seen) }}　
              ·　
              {{ server.note || '无备注' }}
            </p>
            <p v-if="server.registered">
              Agent {{ server.version }}　 Xray {{ server.xray }}　 {{ server.firewall }}　 运行
              {{ Math.floor(server.uptime / 3600) }} 小时
            </p>
            <p class="danger" v-if="server.error">{{ server.error }}</p>
            <p>接入状态　{{ server.install || '等待生成安装命令' }}</p>
            <p>
              连接地址　{{ server.connect_domain || server.host }}
              <button
                v-if="data.admin && server.connect_domain"
                class="text"
                :disabled="busy"
                @click="checkDomain"
              >
                检查 DNS 解析
              </button>
            </p>
            <div class="tools" v-if="data.admin">
              <button class="primary" @click="ticket"><Terminal />安装与迁移命令</button
              ><button v-if="!server.registered" @click="open('ssh')">SSH 自动安装</button>
            </div>
            <button v-if="server.online" @click="act('recheck', {}, false)">
              重新检查公网端口
            </button>
          </div>
        </article>
        <template v-if="page === 2">
          <article v-if="!server" class="empty">
            <Server />请先添加并安装服务器<button @click="go(1)">服务器管理</button>
          </article>
          <template v-else>
            <article class="serverbar">
              <span class="tile"><Server /></span>
              <div>
                <strong>{{ server.name }}</strong
                ><small>{{ server.connect_domain || server.host }}</small>
              </div>
              <span class="badge" :class="{ ok: server.online }">{{
                server.online ? (server.pending ? '同步中' : '在线') : '离线'
              }}</span>
              <div class="fill"></div>
              <span>{{ server.count }} 个节点</span><span>{{ server.users }} 人在线</span
              ><span>{{ bytes(server.used) }} 已用</span
              ><button class="text" @click="go(1)">服务器详情 <ChevronRight /></button>
            </article>
            <div class="notice" v-if="server.error || !server.online">
              {{ server.error || '当前服务器未连接，已有节点将按本地配置继续运行。' }}
            </div>
            <article>
              <div class="toolbar tools">
                <label class="search"
                  ><Search /><input v-model="search" placeholder="搜索节点、端口、落地或备注"
                /></label>
                <select v-model="filter">
                  <option value="">全部状态</option>
                  <option
                    v-for="t in ['正常', '已到期', '流量耗尽', '已停用', '失败', '同步中', '离线']"
                  >
                    {{ t }}
                  </option>
                </select>
                <div class="fill"></div>
                <button
                  :disabled="!checked.length"
                  @click="copy(checked.map((l) => l.link).join('\n'))"
                >
                  <Copy />复制链接
                </button>
                <button :disabled="!checked.length" @click="download"><Download />CSV</button>
                <select
                  :disabled="!checked.length"
                  @change="
                    batch(($event.target as HTMLSelectElement).value)
                    ;($event.target as HTMLSelectElement).value = ''
                  "
                >
                  <option value="">批量操作 {{ checked.length || '' }}</option>
                  <option
                    v-for="op in [
                      'bind-exit',
                      'assign',
                      'renew',
                      'enable',
                      'disable',
                      'reset',
                      'uuid',
                      'keys',
                      'retry',
                      ...(data.admin ? ['delete'] : []),
                    ]"
                    :value="op"
                  >
                    {{ titles[op] }}
                  </option>
                </select>
              </div>
              <div class="table" v-if="shown.length">
                <table>
                  <thead>
                    <tr>
                      <th>
                        <input
                          type="checkbox"
                          :checked="checked.length === shown.length"
                          @change="all"
                        />
                      </th>
                      <th>节点 / 落地</th>
                      <th>端口</th>
                      <th>状态</th>
                      <th>已用 / 额度</th>
                      <th>到期时间</th>
                      <th>最近在线</th>
                      <th>操作</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr v-for="l in shown" :key="l.id">
                      <td><input type="checkbox" v-model="selected" :value="l.id" /></td>
                      <td>
                        <strong>{{ l.name }}</strong
                        ><small>{{ exitName(l.exit_id) }} {{ l.note }}</small>
                      </td>
                      <td class="mono">{{ l.port }}</td>
                      <td>
                        <span class="badge" :class="stateClass(l.status)">{{ l.status }}</span
                        ><small class="danger" v-if="l.error || l.reachable === false">{{
                          l.error || '公网不可达'
                        }}</small>
                      </td>
                      <td>
                        {{ bytes(l.up + l.down) }} / {{ l.quota ? bytes(l.quota) : '不限'
                        }}<progress v-if="l.quota" :value="l.up + l.down" :max="l.quota" /><small
                          v-else
                          >↑ {{ bytes(l.up) }}　↓ {{ bytes(l.down) }}</small
                        >
                      </td>
                      <td>
                        {{ l.expires ? date(l.expires, true) : '永久'
                        }}<small v-if="l.monthly">每月重置</small>
                      </td>
                      <td>
                        {{ date(l.last) }}<small>{{ l.ips.join(', ') }}</small>
                      </td>
                      <td>
                        <div class="tools">
                          <button title="复制链接" class="icon" @click="copy(l.link)">
                            <Copy /></button
                          ><button title="二维码" class="icon" @click="showQr(l.name, l.link)">
                            <QrCode /></button
                          ><button class="text" @click="open('edit', l)">编辑</button
                          ><button
                            class="text"
                            @click="open('renew', { ids: [l.id], price: l.price })"
                          >
                            续费
                          </button>
                        </div>
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <div class="empty" v-else>
                <Network />{{ lines.length ? '没有符合条件的节点' : '当前服务器还没有节点' }}
              </div>
            </article>
          </template>
        </template>
        <template v-if="page === 3">
          <article v-if="!server" class="empty">
            <Server />请先添加服务器<button @click="go(1)">服务器管理</button>
          </article>
          <template v-else>
            <div class="notice" v-if="server.registered && !server.exit_checks">
              批量检测需要新版 Agent。请先更新主控，再在节点服务器执行
              <code>sudo bash /opt/nodeproxy/update.sh</code>，等待重新上线。
            </div>
            <article>
              <h3>
                {{ server.name }}
                <small
                  >共 {{ exits.length }} 个落地 ·
                  {{ exits.filter((e) => health(e) === 'passed').length }} 个可用 ·
                  {{ exits.filter((e) => !e.count).length }} 个空闲</small
                >
                <button class="text" @click="go(2)">前往节点管理 <ChevronRight /></button>
              </h3>
              <div v-if="exits.length" class="toolbar tools">
                <select v-model="exitFilter" aria-label="筛选落地">
                  <option value="">全部落地</option>
                  <option value="free">未绑定</option>
                  <option v-for="(title, key) in healthLabels" :value="key">{{ title }}</option>
                </select>
                <small>{{
                  exitPicked.length ? '已选 ' + exitPicked.length + ' 条' : '可勾选多条操作'
                }}</small>
                <div class="fill"></div>
                <button
                  v-if="data.admin"
                  :disabled="
                    busy ||
                    !!testing ||
                    !server.online ||
                    !server.exit_checks ||
                    !exitRows.length ||
                    (exitPicked.length || exitRows.length) > 500
                  "
                  @click="checkExits(exitPicked.length ? exitPicked : exitRows.map((e) => e.id))"
                >
                  <Activity />{{
                    testing
                      ? '检测中 · 剩余 ' + testing
                      : exitPicked.length
                        ? '检测所选 (' + exitPicked.length + ')'
                        : exitFilter
                          ? '检测筛选结果'
                          : '批量检测'
                  }}
                </button>
                <button
                  class="primary"
                  :disabled="
                    busy ||
                    selectedExits.some((e) => e.checking) ||
                    !availablePicked.length ||
                    !server.online ||
                    !server.routing ||
                    !!server.error
                  "
                  @click="createFromExits"
                >
                  <Network />一对一创建{{
                    availablePicked.length ? ' (' + Math.min(availablePicked.length, 100) + ')' : ''
                  }}
                </button>
              </div>
              <div v-if="exitRows.length" class="table">
                <table>
                  <thead>
                    <tr>
                      <th>
                        <input
                          type="checkbox"
                          aria-label="选择全部落地"
                          :checked="exitRows.every((e) => exitPicked.includes(e.id))"
                          @change="
                            exitPicked = ($event.target as HTMLInputElement).checked
                              ? exitRows.map((e) => e.id)
                              : []
                          "
                        />
                      </th>
                      <th>落地名称</th>
                      <th v-if="data.admin">地址</th>
                      <th v-if="data.admin">认证方式</th>
                      <th>检测结果</th>
                      <th>绑定节点</th>
                      <th v-if="data.admin">操作</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr v-for="e in exitRows" :key="e.id">
                      <td>
                        <input
                          type="checkbox"
                          :aria-label="'选择 ' + e.name"
                          v-model="exitPicked"
                          :value="e.id"
                        />
                      </td>
                      <td>
                        <strong>{{ e.name }}</strong
                        ><small>SOCKS5</small>
                      </td>
                      <td v-if="data.admin" class="mono">
                        {{ e.host.includes(':') ? '[' + e.host + ']' : e.host }}:{{ e.port }}
                      </td>
                      <td v-if="data.admin">{{ e.user ? '用户名和密码' : '免认证' }}</td>
                      <td>
                        <span
                          class="badge"
                          :class="{
                            ok: health(e) === 'passed',
                            bad: ['failed', 'timeout'].includes(health(e)),
                          }"
                          >{{ healthLabels[health(e)] }}</span
                        >
                        <small v-if="e.health"
                          >{{ e.health.ms }} ms · {{ date(e.health.at) }}</small
                        >
                      </td>
                      <td>{{ e.count }} 条</td>
                      <td v-if="data.admin">
                        <div class="tools">
                          <button
                            class="text"
                            :disabled="busy || !!testing || !server.online || !server.exit_checks"
                            @click="checkExits([e.id])"
                          >
                            检测
                          </button>
                          <button class="text" @click="open('socks', e)">编辑</button>
                          <button
                            class="text danger"
                            :disabled="!!e.count"
                            :title="e.count ? '请先解除节点绑定' : ''"
                            @click="act('remove-socks', { id: e.id })"
                          >
                            删除
                          </button>
                        </div>
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <div class="empty" v-else>
                <Route />{{ exits.length ? '没有符合条件的落地' : '当前服务器还没有 SOCKS5 落地' }}
              </div>
              <div class="pad">
                <p>
                  检测由节点服务器通过落地访问主控健康检查地址，每批最多 500
                  条。选择空闲落地后可按导入顺序一对一创建，单次最多 100 条。
                </p>
              </div>
            </article>
          </template>
        </template>
        <article v-if="page === 5">
          <div class="table">
            <table>
              <thead>
                <tr>
                  <th>订阅名称</th>
                  <th>订阅访问次数</th>
                  <th>节点数</th>
                  <th>最近访问</th>
                  <th>操作</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="c in subscriptions" :key="c.id">
                  <td>{{ c.name }}</td>
                  <td>{{ c.hits }}</td>
                  <td>{{ c.count }}</td>
                  <td>{{ date(c.last) }}</td>
                  <td>
                    <div class="tools">
                      <button @click="copy(c.sub)"><Copy />复制订阅</button
                      ><button class="text" @click="showQr(c.name, c.sub)">二维码</button
                      ><button class="text danger" @click="act('rotate-sub', { id: c.id })">
                        重置
                      </button>
                      <button
                        class="text"
                        @click="open('subscription', { id: c.id, name: c.name })"
                      >
                        改名
                      </button>
                      <button
                        v-if="!c.count"
                        class="text danger"
                        @click="act('remove-subscription', { id: c.id })"
                      >
                        删除
                      </button>
                    </div>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
          <div class="empty" v-if="!subscriptions.length">
            <Rss />创建订阅后，在节点管理中选中节点并选择「加入订阅」
          </div>
        </article>
        <article v-if="page === 4">
          <div class="table">
            <table>
              <thead>
                <tr>
                  <th>模板名称</th>
                  <th>借用站点</th>
                  <th>有效期</th>
                  <th>流量</th>
                  <th>售价</th>
                  <th>操作</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="t in data.templates">
                  <td>{{ t.name }}</td>
                  <td>{{ t.site }}:{{ t.site_port }}</td>
                  <td>{{ t.days ? t.days + ' 天' : '永久' }}</td>
                  <td>{{ t.quota ? bytes(t.quota) : '不限' }}</td>
                  <td>{{ money(t.price) }}</td>
                  <td>
                    <button class="text" @click="open('template', t)">编辑</button
                    ><button class="text danger" @click="act('remove-template', { name: t.name })">
                      删除
                    </button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
          <div class="empty" v-if="!data.templates.length">
            <SlidersHorizontal />保存常用额度和有效期，开通时可直接套用
          </div>
        </article>
        <template v-if="page === 6">
          <div class="grid stats three">
            <article v-for="(v, i) in cash">
              <div>
                <p>{{ ['累计收入', '累计成本', '利润'][i] }}</p>
                <strong>{{ money(v) }}</strong>
              </div>
            </article>
          </div>
          <article>
            <h3>收支与续费记录</h3>
            <div class="table">
              <table>
                <thead>
                  <tr>
                    <th>时间</th>
                    <th>项目</th>
                    <th>收支</th>
                    <th>说明</th>
                  </tr>
                </thead>
                <tbody>
                  <tr v-for="l in data.ledger">
                    <td>{{ date(l.at) }}</td>
                    <td>{{ l.name }}</td>
                    <td>{{ money(l.amount) }}</td>
                    <td>{{ l.note }}</td>
                  </tr>
                </tbody>
              </table>
            </div>
            <div class="empty" v-if="!data.ledger.length">暂无收支</div>
          </article>
        </template>
        <article v-if="page === 7">
          <h3>任务记录</h3>
          <div class="table">
            <table>
              <thead>
                <tr>
                  <th>服务器</th>
                  <th>任务</th>
                  <th>提交时间</th>
                  <th>已处理</th>
                  <th>操作</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="j in jobs">
                  <td>{{ j.server }}</td>
                  <td>{{ titles[j.job.title] || j.job.title }}</td>
                  <td>{{ date(j.job.at) }}</td>
                  <td>
                    {{ j.job.items.filter((x) => x[2] !== '等待同步').length }} /
                    {{ j.job.items.length }}
                  </td>
                  <td><button class="text" @click="showJob(j.job)">查看详情</button></td>
                </tr>
              </tbody>
            </table>
          </div>
          <div class="empty" v-if="!jobs.length"><ClipboardList />暂无任务</div>
        </article>
        <article v-if="page === 8">
          <h3>最近操作 <small>最近 150 条</small></h3>
          <div class="table">
            <table>
              <thead>
                <tr>
                  <th>时间</th>
                  <th>账号</th>
                  <th>服务器</th>
                  <th>操作</th>
                  <th>详情</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="l in data.logs">
                  <td>{{ date(l.at) }}</td>
                  <td>{{ l.actor }}</td>
                  <td>{{ l.server || '—' }}</td>
                  <td>{{ titles[l.action] || l.action }}</td>
                  <td>{{ l.detail }}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </article>
        <template v-if="page === 9">
          <article>
            <h3>账户安全</h3>
            <div class="pad tools">
              <button @click="open('password')">修改密码</button
              ><button @click="totp">{{ data.otp ? '关闭' : '开启' }}两步验证</button>
            </div>
          </article>
          <article v-if="data.admin">
            <h3>管理员与员工<button class="text" @click="open('account')">新增员工</button></h3>
            <div class="pad">
              <div class="row" v-for="name in data.accounts">
                {{ name }}
                <button
                  v-if="name !== data.user"
                  class="text danger"
                  @click="act('remove-account', { name })"
                >
                  移除</button
                ><small v-else>管理员</small>
              </div>
            </div>
          </article>
          <article>
            <h3>版本与备份</h3>
            <div class="pad">
              <p>NodeProxy v{{ data.version }} · Xray-core v{{ data.xray }}</p>
              <p>每 24 小时加密备份，保留 7 天。恢复和版本切换由服务器命令行执行。</p>
              <button v-if="data.admin" @click="act('backup', {}, false)">立即备份</button>
            </div>
          </article>
        </template>
      </main>
    </div>
    <div class="shade" v-if="modal" @click.self="!busy && dismiss()">
      <form class="modal" @submit.prevent="submit">
        <h2>
          {{
            modal === 'server' && form.id
              ? '编辑服务器'
              : modal === 'socks'
                ? (form.id ? '编辑' : '添加') + ' SOCKS5 落地'
                : titles[modal]
          }}<button type="button" class="icon" :disabled="busy" @click="dismiss()"><X /></button>
        </h2>
        <div class="fields">
          <div
            class="full note"
            v-if="
              [
                'create',
                'edit',
                'ssh',
                'renew',
                'assign',
                'ticket',
                'socks',
                'bind-exit',
                'import-socks',
              ].includes(modal)
            "
          >
            <Server />{{ server.name }}　{{ server.host }}
          </div>
          <template v-if="modal === 'ticket'"
            ><p class="full">
              此命令永久有效，可重复使用。迁移时在新服务器执行同一条命令，检查通过后将接管该服务器的全部节点。
            </p>
            <p class="full" v-if="server.connect_domain">
              确认新机端口可用后，将 {{ server.connect_domain }} 的 DNS 记录指向新
              IP，保持灰色云朵（仅 DNS）。待缓存更新后再关闭旧机。
            </p>
            <p class="full danger" v-else>
              当前使用 IP 连接。迁移到不同 IP 后需要更新二维码。建议发放前先配置固定连接域名。
            </p>
            <p class="full">
              持有命令的人可以接管节点，请勿分享。若发生泄露，请立即重置并核实当前服务器。
            </p>
            <textarea class="full mono" rows="5" readonly :value="cmd"></textarea
            ><button type="button" class="primary" :disabled="busy || !cmd" @click="copy(cmd)">
              复制安装命令</button
            ><button type="button" class="danger" :disabled="busy || !cmd" @click="rotateTicket">
              重置安装命令
            </button></template
          >
          <template v-if="modal === 'ssh'">
            <label
              >SSH 端口<input
                required
                v-model.number="form.port"
                min="1"
                max="65535"
                type="number"
                @input="form.pin = ''" /></label
            ><label>用户名<input required v-model="form.user" /></label>
            <button type="button" class="full" :disabled="busy" @click="pin">
              获取 SSH 主机指纹
            </button>
            <template v-if="form.pin"
              ><code class="full">{{ form.pin }}</code
              ><label class="full line"
                ><input
                  required
                  type="checkbox"
                  v-model="form.accept"
                />我已与服务器提供方核对指纹</label
              ></template
            >
            <label class="full"
              >认证方式<select v-model="form.private_key" @change="form.password = ''">
                <option :value="false">密码</option>
                <option :value="true">SSH 私钥</option>
              </select></label
            >
            <label class="full" v-if="form.private_key"
              >未加密的 SSH 私钥<textarea
                required
                rows="5"
                autocomplete="off"
                v-model="form.password"
              ></textarea></label
            ><label class="full" v-else
              >密码<input type="password" autocomplete="off" required v-model="form.password"
            /></label>
            <small class="full">仅用于本次安装。请使用 root 或具备免密 sudo 权限的账号。</small>
          </template>
          <template v-if="modal === 'server'">
            <label>服务器名称<input required v-model="form.name" placeholder="香港 01" /></label
            ><label>公网 IP<input required v-model.trim="form.host" /></label>
            <label class="full"
              >连接域名（可选，必须灰色云朵；不填用 IP）
              <input
                v-model.trim="form.connect_domain"
                placeholder="例如 hk01.example.com"
                maxlength="253"
              />
              <small
                >用于链接、二维码和订阅。使用 Cloudflare 时请选择「仅
                DNS」。迁移时保留域名，只更新解析记录。REALITY 借用站点单独设置。</small
              >
            </label>
            <label class="full">分组<input v-model="form.group" /></label>
            <label
              >最小端口<input
                type="number"
                min="1024"
                max="65535"
                required
                v-model.number="form.lo" /></label
            ><label
              >最大端口<input
                type="number"
                :min="form.lo"
                max="65535"
                required
                v-model.number="form.hi"
            /></label>
          </template>
          <template v-if="['create', 'template', 'edit'].includes(modal) && !ports.length">
            <div class="full note" v-if="modal !== 'template'">
              VLESS　/　TCP　/　REALITY　·　Vision
            </div>
            <label v-if="modal === 'create' && data.templates.length" class="full"
              >快速套用<select @change="applyTemplate(($event.target as HTMLSelectElement).value)">
                <option value="">自定义</option>
                <option v-for="t in data.templates">{{ t.name }}</option>
              </select></label
            >
            <label :class="{ full: modal !== 'edit' }"
              >{{ modal === 'create' ? '名称前缀' : '名称' }}<input v-model="form.name" required
            /></label>
            <label v-if="modal === 'edit'"
              >端口<input
                required
                type="number"
                :min="server.lo"
                :max="server.hi"
                v-model.number="form.port"
            /></label>
            <template v-if="modal === 'create'"
              ><label
                >创建数量<input
                  required
                  type="number"
                  min="1"
                  max="100"
                  v-model.number="form.count" /></label
              ><label
                >起始端口<input
                  required
                  type="number"
                  :min="server.lo"
                  :max="server.hi"
                  v-model.number="form.start" /></label
            ></template>
            <label
              >REALITY 借用站点<input placeholder="默认 www.apple.com" v-model="form.site" /></label
            ><label
              >站点端口<input
                type="number"
                required
                min="1"
                max="65535"
                v-model.number="form.site_port"
            /></label>
            <label
              >流量上限（GiB，0 不限）<input
                type="number"
                required
                min="0"
                step="0.01"
                v-model.number="form.gb"
            /></label>
            <label
              >重置周期<select v-model="form.monthly">
                <option :value="false">不自动重置</option>
                <option :value="true">每月 1 日 UTC</option>
              </select></label
            >
            <label v-if="modal === 'edit'"
              >到期时间（空为永久）<input type="datetime-local" v-model="form.expiresAt"
            /></label>
            <label v-else
              >有效天数（0 永久）<input
                required
                type="number"
                min="0"
                max="36500"
                v-model.number="form.days"
            /></label>
            <label
              >每条售价（元）<input
                type="number"
                step="0.01"
                min="0"
                required
                v-model.number="form.yuan"
            /></label>
          </template>
          <template v-if="modal === 'create' && ports.length">
            <div class="full">
              <h3>将创建 {{ ports.length }} 条独立节点</h3>
              <p>借用站点　{{ form.site || 'www.apple.com' }}:{{ form.site_port }}</p>
              <p>出站方式　{{ allocation ? 'SOCKS5 一对一绑定' : exitName(form.exit_id) }}</p>
              <p>
                跳过
                {{ ports.at(-1)! - form.start + 1 - ports.length }} 个已占用端口，确认后立即启用。
              </p>
              <div v-if="allocation" class="table">
                <table>
                  <thead>
                    <tr>
                      <th>顺序</th>
                      <th>端口</th>
                      <th>SOCKS5 落地</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr v-for="(port, i) in ports" :key="port">
                      <td>{{ i + 1 }}</td>
                      <td class="mono">{{ port }}</td>
                      <td>{{ allocation.names[i] }}</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <div v-else class="chips">
                <span v-for="p in ports">{{ p }}</span>
              </div>
            </div>
          </template>
          <template v-if="modal === 'renew'">
            <label
              >续费天数<input required type="number" min="1" v-model.number="form.days" /></label
            ><label
              >每条实收（元）<input
                type="number"
                required
                min="0"
                step="0.01"
                v-model.number="form.yuan"
            /></label>
            <div class="full tools">
              <button type="button" v-for="n in [30, 90, 180, 365]" @click="form.days = n">
                {{ n }} 天
              </button>
            </div>
            <small class="full"
              >共
              {{ form.ids.length }}
              条，永久节点将从今天开始计时。续费会启用节点，已耗尽的流量需另行重置。</small
            ></template
          >
          <label v-if="modal === 'subscription'" class="full"
            >订阅名称<input required v-model.trim="form.name"
          /></label>
          <template v-if="modal === 'import-socks'">
            <label class="full"
              >名称前缀<input v-model.trim="form.name" placeholder="落地"
            /></label>
            <label class="full"
              >导入文本文件（可选）<input
                type="file"
                accept=".txt,text/plain"
                @change="readEntries"
            /></label>
            <label class="full"
              >每行一条，格式为 IP:端口:账号:密码
              <textarea
                v-model="form.entries"
                rows="9"
                class="mono"
                required
                autocomplete="off"
                spellcheck="false"
                placeholder="粘贴落地列表，免认证时使用 IP:端口::"
              ></textarea>
            </label>
            <small class="full"
              >已填写 {{ importedCount }} / 500 条。IPv6
              地址请加方括号。按行自动编号，重复记录跳过。密码冲突或格式错误时整批暂不写入。</small
            >
          </template>
          <template v-if="modal === 'socks'">
            <label class="full"
              >落地名称<input required v-model.trim="form.name" placeholder="例如 东京出口 01"
            /></label>
            <label
              >SOCKS5 地址<input required v-model.trim="form.host" placeholder="公网 IP 或域名"
            /></label>
            <label
              >端口<input type="number" min="1" max="65535" required v-model.number="form.port"
            /></label>
            <label
              >用户名（可选）<input
                v-model="form.user"
                autocomplete="off"
                placeholder="免认证时留空"
            /></label>
            <label
              >密码<input
                type="password"
                autocomplete="new-password"
                v-model="form.password"
                :required="!!form.user && !form.id"
                :placeholder="form.id && form.user ? '留空保留原密码' : '免认证时留空'"
            /></label>
            <small class="full"
              >请使用可信落地。SOCKS5 用户名密码认证本身不加密。{{
                form.id
                  ? '更改地址、端口或用户名后需重新输入密码。清空用户名与密码可改为免认证。'
                  : ''
              }}</small
            >
            <div v-if="form.id && form.count" class="full note">
              保存将同步更新绑定此落地的 {{ form.count }} 条节点，分享链接保持不变。
            </div>
          </template>
          <template v-if="['create', 'edit', 'bind-exit'].includes(modal) && !ports.length">
            <div class="full tools">
              <label class="fill"
                >SOCKS5 落地<select v-model="form.exit_id">
                  <option v-if="modal === 'bind-exit'" disabled value="__choose">
                    请选择出站方式
                  </option>
                  <option value="">服务器直连（不绑定）</option>
                  <option v-if="modal === 'create'" value="__unique">
                    一对一绑定（按导入顺序）
                  </option>
                  <option v-for="e in exits" :key="e.id" :value="e.id">{{ e.name }}</option>
                </select></label
              >
              <button v-if="data.admin" type="button" @click="addExit"><Plus />添加落地</button>
            </div>
            <template v-if="modal === 'create' && form.exit_id === '__unique'">
              <label class="full line"
                ><input type="checkbox" v-model="form.passed_only" />只使用检测通过的落地</label
              >
              <div class="full" :class="availableCount < form.count ? 'danger' : 'note'">
                {{ form.exit_pool.length ? '所选落地' : '当前服务器' }}中有
                {{ availableCount }} 个符合条件，需
                {{ form.count }} 个。自动跳过已绑定、检测中和检测失败的落地。
              </div>
            </template>
            <small v-if="modal === 'bind-exit'" class="full"
              >将更改选中的 {{ form.ids.length }} 条节点，原链接和二维码保持不变。</small
            >
            <small class="full" v-if="form.exit_id && form.exit_id !== '__choose'">{{
              server.routing
                ? '落地不可用时不会自动切换为直连。'
                : '请在节点服务器运行 sudo bash /opt/nodeproxy/update.sh，升级后再绑定。'
            }}</small>
          </template>
          <template v-if="modal === 'ledger'"
            ><label>项目名称<input required v-model="form.name" /></label
            ><label
              >金额（支出请填负数）<input
                required
                type="number"
                step="0.01"
                v-model.number="form.yuan" /></label
          ></template>
          <label v-if="modal === 'assign'" class="full"
            >订阅分组<select v-model="form.customer" required>
              <option disabled value="">请选择订阅</option>
              <option value="__remove">从订阅移除</option>
              <option v-for="c in subscriptions" :value="c.id">{{ c.name }}</option>
            </select></label
          >
          <label
            v-if="['ledger', 'server', 'create', 'edit'].includes(modal) && !ports.length"
            class="full"
            >备注<input v-model="form.note" placeholder="选填"
          /></label>
          <template v-if="modal === 'account' || modal === 'password'"
            ><label class="full" v-if="modal === 'account'"
              >账号<input required v-model="form.name" /></label
            ><label class="full"
              >新密码<input
                required
                type="password"
                autocomplete="new-password"
                minlength="12"
                placeholder="至少 12 位"
                v-model="form.password" /></label
          ></template>
          <template v-if="modal === 'totp'"
            ><img v-if="qr" :src="qr" class="full" /><label class="full"
              >输入验证器中的六位动态码{{ data.otp ? '以关闭验证' : '以绑定'
              }}<input required v-model="form.code" /></label
          ></template>
          <template v-if="modal === 'qr'"
            ><img class="full" :src="qr" /><textarea
              readonly
              rows="4"
              class="full"
              :value="form.link"
            ></textarea
            ><a class="button" :download="form.name + '.png'" :href="qr">下载二维码</a
            ><button type="button" @click="copy(form.link)">复制链接</button></template
          >
          <div v-if="modal === 'job' && currentJob" class="full">
            <p>{{ titles[currentJob.title] }} · {{ currentJob.items.length }} 条</p>
            <div v-for="item in currentJob.items" class="row">
              {{ item[1] }}<span class="badge" :class="stateClass(item[2])">{{ item[2] }}</span>
            </div>
          </div>
          <div class="full danger" v-if="error">{{ error }}</div>
        </div>
        <footer v-if="!['qr', 'job', 'ticket'].includes(modal)">
          <button type="button" :disabled="busy" @click="ports.length ? (ports = []) : dismiss()">
            {{ ports.length ? '上一步' : '取消' }}
          </button>
          <button
            class="primary"
            :disabled="
              busy ||
              (modal === 'import-socks' && (importedCount < 1 || importedCount > 500)) ||
              (modal === 'create' &&
                !ports.length &&
                form.exit_id === '__unique' &&
                availableCount < form.count) ||
              form.exit_id === '__choose' ||
              (modal === 'ssh' && (!form.pin || !form.accept))
            "
          >
            {{
              busy
                ? '处理中…'
                : modal === 'create'
                  ? ports.length
                    ? '确认创建'
                    : '检测并预览端口'
                  : modal === 'import-socks'
                    ? '确认导入'
                    : modal === 'ssh'
                      ? '开始安装'
                      : '确认保存'
            }}
          </button>
        </footer>
      </form>
    </div>
  </div>
</template>
