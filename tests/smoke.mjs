// Run only against an isolated test database and a local Xray binary.
import assert from 'node:assert/strict'
import { testExits } from './egress.mjs'
import { spawn } from 'node:child_process'
import { randomUUID, randomBytes } from 'node:crypto'
import { setTimeout as wait } from 'node:timers/promises'
import { resolve, join } from 'node:path'
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs'
import { createServer, connect } from 'node:net'
const xe = process.platform === 'win32' ? '.exe' : ''
const dir = resolve(process.env.TEST_WORKDIR || '.local/smoke')
mkdirSync(dir, { recursive: true })
const url = 'http://127.0.0.1:18609'
const xray = resolve(process.env.XRAY_BIN)
const cfg = JSON.parse(readFileSync('deploy/xray.json'))
cfg.api.listen = '127.0.0.1:17609'
// Only in this loopback test, permit the local echo endpoint.
cfg.outbounds
  .find((o) => o.tag === 'direct')
  .settings.firewall.unshift({ action: 'allow', ip: ['127.0.0.1'], port: 17611 })
writeFileSync(join(dir, 'config.json'), JSON.stringify(cfg))
const children = []
function run(file, args, env = {}) {
  const proc = spawn(file, args, {
    cwd: dir,
    env: { ...process.env, ...env },
    windowsHide: true,
    stdio: 'inherit',
  })
  children.push(proc)
  return proc
}
const secret = () => randomBytes(32).toString('hex')
const socksPassword = secret()
let rejected = 0
// A loopback-only SOCKS5 endpoint returns a distinct response so a direct
// connection to the echo server cannot accidentally make the test pass.
const socks = createServer((socket) => {
  let data = Buffer.alloc(0)
  let stage = 0
  let anonymous = false
  socket.on('error', () => {})
  socket.on('data', (chunk) => {
    data = Buffer.concat([data, chunk])
    if (stage === 0 && data.length >= 3) {
      anonymous = data[2] === 0
      assert.deepEqual([...data.subarray(0, 3)], [5, 1, anonymous ? 0 : 2])
      data = data.subarray(3)
      socket.write(Buffer.from([5, anonymous ? 0 : 2]))
      stage = anonymous ? 2 : 1
    }
    if (stage === 1 && data.length >= 3 + data[1]) {
      const offset = 3 + data[1]
      const end = offset + data[offset - 1]
      if (data.length < end) return
      if (
        data.subarray(2, offset - 1).toString() !== 'local' ||
        data.subarray(offset, end).toString() !== socksPassword
      ) {
        rejected++
        socket.end(Buffer.from([1, 1]))
        return
      }
      data = data.subarray(end)
      socket.write(Buffer.from([1, 0]))
      stage++
    }
    if (stage === 2 && data.length >= 10) {
      assert.deepEqual([...data.subarray(0, 8)], [5, 1, 0, 1, 127, 0, 0, 1])
      assert.equal(data.readUInt16BE(8), 17611)
      data = data.subarray(10)
      socket.write(Buffer.from([5, 0, 0, 1, 127, 0, 0, 1, 0, 0]))
      stage++
    }
    if (stage === 3 && data.length) {
      stage++
      socket.end(
        'HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 9\r\n\r\n' +
          (anonymous ? 'via-guest' : 'via-socks'),
      )
    }
  })
})
const env = {
  NP_URL: url,
  NP_BIND: '127.0.0.1:18609',
  NP_MASTER_KEY: process.env.TEST_KEY,
  NP_ADMIN_PASSWORD: process.env.TEST_PASSWORD,
  DATABASE_URL: process.env.TEST_DATABASE_URL,
}
assert(env.NP_MASTER_KEY && env.DATABASE_URL && env.NP_ADMIN_PASSWORD)
let cookie = ''
async function api(path, body) {
  const res = await fetch(url + '/api/v1/' + path, {
    method: body ? 'POST' : 'GET',
    headers: { 'x-nodeproxy': '1', 'content-type': 'application/json', cookie },
    body: JSON.stringify(body),
  })
  if (res.headers.get('set-cookie')) cookie = res.headers.get('set-cookie').split(';')[0]
  const data = await res.json()
  if (!res.ok) throw Error(data.error)
  return data
}
async function until(check) {
  for (let i = 0; i < 80; i++) {
    if (await check()) return
    await wait(350)
  }
  throw Error('Timed out')
}
const installToken = (command) => command.match(/--token ([0-9a-f]{64})'/)[1]
async function enroll(id, command, key, host) {
  const res = await fetch(url + '/agent/enroll', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Real-IP': host },
    body: JSON.stringify({ id, key, token: installToken(command) }),
  })
  if (!res.ok) throw Error('Enrollment refused')
  return (await res.json()).state
}
const startX = () => run(xray, ['run', '-c', 'config.json'])
const panel = () => run(resolve('target/debug/panel' + xe), [], env)
const login = () => api('login', { user: 'admin', password: env.NP_ADMIN_PASSWORD })
let blocker = createServer((c) => c.end())
const echo = createServer((c) =>
  c.once('data', () =>
    c.end('HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 8\r\n\r\nverified'),
  ),
)
try {
  let p = panel(),
    x = startX()
  await until(async () =>
    fetch(url + '/health')
      .then((r) => r.ok)
      .catch(() => false),
  )
  await login()
  console.log('LOGIN OK')
  let server = ''
  const state = () => api('state?server=' + server)
  server = (await state()).servers.find((s) => s.name === '香港 01')?.id || ''
  const action = (op, data = {}) => api('action', { op, server, rid: randomUUID(), ...data })
  if (!server)
    server = (
      await action('server', {
        host: '127.0.0.1',
        name: '香港 01',
        group: '亚洲',
        lo: 20000,
        hi: 29999,
      })
    ).id
  const machine = (await state()).servers.find((s) => s.id === server)
  const selected = async () => (await state()).servers.find((s) => s.id === server)
  const meta = join(dir, 'agent.json')
  const command = (await action('ticket')).command
  if (!machine.registered) {
    const key = secret()
    await enroll(server, command, key, '127.0.0.1')
    writeFileSync(meta, JSON.stringify({ NP_KEY: key, NP_ID: server }))
  }
  const startAgent = () =>
    run(resolve('target/debug/agent' + xe), [], {
      NP_URL: url.replace('http', 'ws') + '/agent',
      XRAY_PORT: '17609',
      XRAY_BIN: xray,
      ...JSON.parse(readFileSync(meta)),
    })
  let agent = startAgent()
  await until(async () => {
    let s = await selected()
    return s.online && !s.pending
  })
  console.log('AGENT REGISTERED')
  const other =
    (await state()).servers.find((s) => s.id !== server)?.id ||
    (await action('server', { server: '', host: '127.0.0.2', name: '备用', lo: 20000, hi: 29999 }))
      .id
  const otherState = () => api('state?server=' + other)
  const otherMeta = join(dir, 'secondary.json')
  if (!(await otherState()).servers.find((s) => s.id === other).registered) {
    const cmd = (await action('ticket', { server: other })).command
    const key = secret()
    await enroll(other, cmd, key, '127.0.0.2')
    writeFileSync(otherMeta, JSON.stringify({ NP_KEY: key, NP_ID: other }))
  }
  cfg.api.listen = '127.0.0.1:17612'
  writeFileSync(join(dir, 'secondary-core.json'), JSON.stringify(cfg))
  run(xray, ['run', '-c', 'secondary-core.json'])
  run(resolve('target/debug/agent' + xe), [], {
    NP_URL: url.replace('http', 'ws') + '/agent',
    XRAY_PORT: '17612',
    XRAY_BIN: xray,
    NP_DB: 'secondary.db',
    ...JSON.parse(readFileSync(otherMeta)),
  })
  await until(async () => (await state()).servers.every((s) => s.online && !s.pending))
  let lines = (await state()).lines
  await new Promise((res, rej) => socks.on('error', rej).listen(0, '127.0.0.1', res))
  const profile = {
    name: '出口 A',
    host: '127.0.0.1',
    port: socks.address().port,
    user: 'local',
    password: socksPassword,
  }
  await assert.rejects(action('socks', { ...profile, password: '' }))
  await assert.rejects(action('socks', { ...profile, host: '10.1.2.3' }))
  const { id: exit_id } = await action('socks', profile)
  assert(!JSON.stringify(await state()).includes(socksPassword))
  assert.equal((await otherState()).exits.length, 0)
  if (lines.length === 0) {
    await new Promise((res, rej) => blocker.on('error', rej).listen(20001, '127.0.0.1', res))
    const params = {
      name: '香港',
      exit_id,
      count: 100,
      start: 20000,
      site: '',
      site_port: 443,
      days: 30,
      quota: 107374182400,
    }
    const { ports, site } = await action('preview', params)
    assert.equal(site, 'www.apple.com')
    assert.equal(ports.length, 100)
    assert(!ports.includes(20001))
    console.log('SITE AND CONFLICT OK')
    const batch = { ...params, ports, rid: randomUUID() }
    const { job } = await action('create', batch)
    assert.equal((await action('create', batch)).job, job)
    await until(async () => !(await selected()).pending)
    lines = (await state()).lines
  }
  console.log('STATUS', lines.length, lines[0]?.status, lines[0]?.error)
  assert.equal(lines.length, 100)
  assert(lines.every((l) => l.exit_id === exit_id))
  await assert.rejects(action('remove-socks', { id: exit_id }))
  assert.equal(new Set(lines.map((l) => l.link.split('@')[0])).size, 100)
  const ids = [lines[0].id]
  const active = async () => {
    let r = await state()
    return (
      r.lines.every((l) => l.status === '正常') && !r.servers.find((s) => s.id === server).pending
    )
  }
  await action('enable', { ids })
  await until(active)
  await action('disable', { ids })
  await until(async () => {
    const r = await state()
    return r.lines[0].status === '已停用' && r.lines[1].status === '正常'
  })
  await action('enable', { ids })
  await until(active)
  console.log('100 INBOUNDS AND ENABLE/DISABLE OK')
  await action('reset', { ids })
  await until(async () => {
    let l = (await state()).lines[0]
    return l.status === '正常' && !l.up && !l.down
  })
  await new Promise((res, rej) => echo.on('error', rej).listen(17611, '127.0.0.1', res))
  const link = new URL(lines[0].link)
  const param = (k) => link.searchParams.get(k)
  const client = {
    inbounds: [{ protocol: 'http', listen: '127.0.0.1', port: 17610 }],
    outbounds: [
      {
        protocol: 'vless',
        settings: {
          address: link.hostname,
          port: Number(link.port),
          id: link.username,
          encryption: 'none',
          flow: param('flow'),
        },
        streamSettings: {
          network: 'raw',
          security: 'reality',
          realitySettings: {
            serverName: param('sni'),
            fingerprint: param('fp'),
            password: param('pbk'),
            shortId: param('sid'),
          },
        },
      },
    ],
  }
  writeFileSync(join(dir, 'client.json'), JSON.stringify(client))
  const proxy = run(xray, ['run', '-c', 'client.json'])
  await wait(1100)
  const requestThroughClient = () =>
    new Promise((res, rej) => {
      let output = ''
      const c = connect(17610, '127.0.0.1', () =>
        c.write(
          'GET http://127.0.0.1:17611/ HTTP/1.1\r\nHost: 127.0.0.1:17611\r\nConnection: close\r\n\r\n',
        ),
      )
      c.setTimeout(15000, () => c.destroy(Error('request timed out')))
      c.on('data', (b) => {
        output += b.toString()
        if (output.includes('verified') || output.includes('via-socks')) c.end()
      })
        .on('error', rej)
        .on('close', () => res(output))
    })
  assert.match(await requestThroughClient(), /via-socks/)
  await action('socks', { ...profile, id: exit_id, password: secret() })
  await until(active)
  assert.doesNotMatch(await requestThroughClient().catch(() => ''), /verified|via-socks/)
  assert(rejected > 0)
  await action('socks', { ...profile, id: exit_id })
  await until(active)
  assert.match(await requestThroughClient(), /via-socks/)
  await assert.rejects(action('socks', { ...profile, id: exit_id, port: 12345, password: '' }))
  const guest = await action('socks', { ...profile, name: '免认证出口', user: '', password: '' })
  await action('edit', { ...lines[0], exit_id: guest.id })
  await until(active)
  assert.match(await requestThroughClient(), /via-guest/)
  await assert.rejects(action('bind-exit', { ids, exit_id: randomUUID() }))
  await action('bind-exit', { ids: [lines[0].id, lines[1].id], exit_id: '' })
  await until(active)
  await action('remove-socks', { id: guest.id })
  assert.match(await requestThroughClient(), /verified/)
  assert.equal((await state()).lines[0].link, lines[0].link)
  assert.equal((await state()).lines[2].exit_id, exit_id)
  lines = (await state()).lines
  console.log('SOCKS5 AUTH, NO DIRECT FALLBACK, LIVE REBIND AND LINK STABILITY OK')
  proxy.kill()
  await until(async () => {
    let l = (await state()).lines[0]
    return l.up > 0 && l.down > 0
  })
  console.log('REALITY HANDSHAKE AND TRAFFIC OK')
  const first = lines[0]
  await action('edit', { ...first, quota: 1 })
  await until(async () => (await state()).lines[0].status === '流量耗尽')
  await action('edit', { ...first, expires: Math.floor(Date.now() / 1000) - 5 })
  await until(async () => (await state()).lines[0].status === '已到期')
  await action('renew', { ids, days: 30, price: 1000 })
  await until(active)
  assert.equal((await state()).ledger[0].amount, 1000)
  await assert.rejects(action('delete', { server: other, ids }))
  assert.equal((await state()).lines.length, 100)
  assert.equal((await otherState()).lines.length, 0)
  console.log('LIMITS, EXPIRY, RENEWAL AND SERVER ISOLATION OK')
  await action('subscription', { name: '验证订阅' })
  let customer = (await state()).customers[0]
  await action('assign', { ids, customer: customer.id })
  await until(active)
  await action('edit', { ...first, expires: 0, quota: 0, customer: '' })
  await until(active)
  const sub = async (u) => Buffer.from(await (await fetch(u)).text(), 'base64').toString()
  assert.equal(await sub(customer.sub), lines[0].link)
  await action('rotate-sub', { id: customer.id })
  assert.equal((await fetch(customer.sub)).status, 404)
  console.log('ISOLATED SUB AND REVOCATION OK')
  const employee = 'staff-' + randomUUID()
  const pass = secret()
  await action('account', { name: employee, password: pass })
  await api('login', { user: employee, password: pass })
  assert.equal((await state()).admin, false)
  await assert.rejects(action('socks', profile))
  await assert.rejects(action('import-socks', { entries: '127.0.0.1:10001::' }))
  await assert.rejects(action('check-exits', { ids: [exit_id] }))
  assert(!('user' in (await state()).exits[0]))
  await assert.rejects(action('delete', { ids }))
  await assert.rejects(action('ticket', { server: other }))
  await assert.rejects(action('ticket'))
  await assert.rejects(action('rotate-ticket'))
  await assert.rejects(action('backup'))
  await login()
  await action('remove-account', { name: employee })
  console.log('STAFF PERMISSIONS OK')
  await testExits({ action, server: other, state: otherState, until, url, xray, apiPort: 17612 })
  const backup = await action('backup')
  assert(backup.file.endsWith('.np'))
  const checkPort = () =>
    new Promise((res) => {
      let c = connect(lines[0].port, '127.0.0.1', () => {
        c.destroy()
        res(true)
      }).on('error', () => res(false))
    })
  assert(await checkPort())
  p.kill()
  agent.kill()
  x.kill()
  await wait(800)
  x = startX()
  agent = startAgent()
  await until(checkPort)
  console.log('OFFLINE RESTART OK')
  if (process.env.TEST_RESTORE_DB) {
    assert.notEqual(env.DATABASE_URL, process.env.TEST_RESTORE_DB)
    env.DATABASE_URL = process.env.TEST_RESTORE_DB
    const restore = run(
      resolve('target/debug/panel' + xe),
      ['restore', join('backups', backup.file)],
      env,
    )
    assert.equal(await new Promise((resolve) => restore.on('exit', resolve)), 0)
    console.log('ENCRYPTED BACKUP RESTORED IN SECOND DATABASE')
  }
  p = panel()
  await until(async () =>
    fetch(url + '/health')
      .then((r) => r.ok)
      .catch(() => false),
  )
  await login()
  await until(active)
  console.log('RECONNECTION OK')
  assert.equal((await action('ticket')).command, command)
  assert.equal(
    await enroll(server, command, JSON.parse(readFileSync(meta)).NP_KEY, '127.0.0.1'),
    'active',
  )
  const serverForm = { host: '127.0.0.1', name: '香港 01', group: '亚洲', lo: 20000, hi: 29999 }
  await action('server', { ...serverForm, connect_domain: '' })
  const ipLink = (await state()).lines[0].link
  assert.equal(new URL(ipLink).hostname, '127.0.0.1')
  await assert.rejects(
    action('server', { ...serverForm, connect_domain: 'https://bad.example.com/path' }),
  )
  await action('server', { ...serverForm, connect_domain: '  HK01.Example.com ' })
  const before = await state()
  const domainLink = before.lines[0].link
  assert.equal(domainLink, ipLink.replace('@127.0.0.1:', '@hk01.example.com:'))
  assert.equal(new URL(domainLink).searchParams.get('sni'), 'www.apple.com')
  const subUrl = before.customers.find((c) => c.id === customer.id).sub
  assert.equal(await sub(subUrl), domainLink)
  const key = secret()
  await assert.rejects(enroll(server, command, key, '127.0.0.2'))
  const newIp = '127.0.0.3'
  cfg.api.listen = '127.0.0.1:17613'
  writeFileSync(join(dir, 'replacement-core.json'), JSON.stringify(cfg))
  run(xray, ['run', '-c', 'replacement-core.json'])
  const conflict = createServer((c) => c.end())
  await new Promise((res, rej) => conflict.on('error', rej).listen(first.port, newIp, res))
  const replace = () =>
    run(resolve('target/debug/agent' + xe), [], {
      NP_URL: url.replace('http', 'ws') + '/agent',
      XRAY_PORT: '17613',
      XRAY_BIN: xray,
      NP_KEY: key,
      NP_ID: server,
      NP_LOOPBACK: newIp,
      NP_DB: 'replacement.db',
    })
  await enroll(server, command, key, newIp)
  const failed = replace()
  try {
    await until(async () => (await selected()).install.startsWith('接入失败'))
    assert.equal((await selected()).host, '127.0.0.1')
    assert(await checkPort())
  } finally {
    failed.kill()
    conflict.close()
  }
  console.log('CONFLICT KEPT ORIGINAL HOST ONLINE')
  await enroll(server, command, key, newIp)
  const replacement = replace()
  await until(async () => (await selected()).host === newIp && (await active()))
  await wait(4700)
  const moved = await state()
  assert.equal((await selected()).host, newIp)
  assert.equal(moved.lines[2].exit_id, exit_id)
  assert.deepEqual(
    moved.lines.map((l) => l.link),
    before.lines.map((l) => l.link),
  )
  assert.equal(moved.lines[0].up, before.lines[0].up)
  assert.equal(moved.lines[0].down, before.lines[0].down)
  assert.equal(moved.lines[0].expires, before.lines[0].expires)
  assert.equal(await sub(subUrl), domainLink)
  assert.equal((await action('ticket')).command, command)
  assert(!JSON.stringify(moved).includes(installToken(command)))
  assert.notEqual((await action('rotate-ticket')).command, command)
  await assert.rejects(enroll(server, command, secret(), '127.0.0.4'))
  replacement.kill()
  await until(async () => !(await selected()).online)
  replace()
  await until(active)
  assert.equal(await sub(subUrl), domainLink)
  console.log(
    'REUSABLE INSTALL, 100 UNCHANGED LINKS, USAGE, SUBSCRIPTION, ROTATION AND RECONNECT OK',
  )
  if (process.env.HOLD_TEST) await wait(+process.env.HOLD_TEST)
} finally {
  blocker.close()
  echo.close()
  socks.close()
  for (const proc of children) proc.kill()
}
