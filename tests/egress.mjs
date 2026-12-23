import assert from 'node:assert/strict'
import { connect, createServer } from 'node:net'
import { randomBytes } from 'node:crypto'
import { execFileSync } from 'node:child_process'

// Local fixture. It can only reach the test panel's health endpoint.
function endpoint(user, password, panel, available) {
  return createServer((socket) => {
    let buf = Buffer.alloc(0),
      stage = 0
    socket.setTimeout(8000, () => socket.destroy())
    socket.on('error', () => {})
    const receive = (chunk) => {
      buf = Buffer.concat([buf, chunk])
      if (stage === 0 && buf.length >= 2 + buf[1]) {
        const method = user ? 2 : 0
        if (buf[0] !== 5 || !buf.subarray(2, 2 + buf[1]).includes(method)) return socket.destroy()
        buf = buf.subarray(2 + buf[1])
        stage = user ? 1 : 2
        socket.write(Buffer.from([5, method]))
      }
      if (stage === 1 && buf.length >= 3 + buf[1]) {
        const at = 3 + buf[1],
          end = at + buf[at - 1]
        if (buf.length < end) return
        if (
          buf.subarray(2, at - 1).toString() !== user ||
          buf.subarray(at, end).toString() !== password
        )
          return socket.end(Buffer.from([1, 1]))
        buf = buf.subarray(end)
        stage++
        socket.write(Buffer.from([1, 0]))
      }
      if (stage === 2 && buf.length >= 5) {
        const len = buf[3] === 1 ? 10 : 7 + buf[4]
        if (buf.length < len) return
        const ip =
          buf[3] === 1 ? [...buf.subarray(4, 8)].join('.') : buf.subarray(5, len - 2).toString()
        if (ip !== '127.0.0.1' || buf.readUInt16BE(len - 2) !== Number(panel.port) || !available)
          return socket.destroy()
        socket.write(Buffer.from([5, 0, 0, 1, 127, 0, 0, 1, 0, 0]))
        stage++
        buf = buf.subarray(len)
      }
      if (stage === 3 && buf.includes('\r\n\r\n')) {
        if (!buf.toString().startsWith('GET /health HTTP/1.1\r\n')) return socket.destroy()
        stage++
        const target = connect(Number(panel.port), '127.0.0.1', () =>
          target.write('GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n'),
        )
        target.on('error', () => socket.destroy()).pipe(socket)
      }
    }
    socket.on('data', receive)
  })
}

export async function testExits({ action, server, state, until, url, xray, apiPort }) {
  const call = (op, v = {}) => action(op, { ...v, server })
  const fixtures = [],
    rows = []
  const password = randomBytes(14).toString('hex') + ':special@!'
  try {
    for (let i = 0; i < 101; i++) {
      const user = i === 99 ? '' : 'user' + i,
        pass = user ? password : ''
      const listener = endpoint(user, pass, new URL(url), i < 100)
      await new Promise((res, rej) => listener.on('error', rej).listen(0, '127.0.0.1', res))
      fixtures.push(listener)
      rows.push('127.0.0.1:' + listener.address().port + ':' + user + ':' + pass)
    }
    await assert.rejects(call('import-socks', { entries: rows[0] + '\ninvalid' }), /第 2 行/)
    assert.equal((await state()).exits.length, 0)
    const { ids, skipped } = await call('import-socks', {
      name: '测试',
      entries: rows.concat(rows[0]).join('\r\n'),
    })
    assert.equal(skipped, 1)
    assert.equal(ids.length, 101)
    assert.deepEqual(
      (await state()).exits.map((e) => e.id),
      ids,
    )
    await assert.rejects(call('import-socks', { entries: rows[0] + 'other' }), /密码不同/)
    assert(!JSON.stringify(await state()).includes(password))
    await assert.rejects(call('check-exits', { ids: [ids[0], ids[0]] }))
    await call('check-exits', { ids })
    await until(async () => (await state()).exits.every((e) => !e.checking && e.health))
    const checks = (await state()).exits
    console.log(
      'HEALTH RESULTS',
      checks.filter((e) => e.health.status === 'passed').length,
      checks[0].health,
      checks[99].health,
    )
    assert(checks.slice(0, 100).every((e) => e.health.status === 'passed' && e.health.ms >= 1))
    assert.equal(checks[100].health.status, 'failed')
    const params = {
      name: '线路',
      one_to_one: true,
      passed_only: true,
      count: 100,
      start: 24100,
      site_port: 443,
    }
    await assert.rejects(call('preview', { ...params, exit_pool: ids.slice(0, 99) }), /仅 99 个/)
    const { ports, allocation } = await call('preview', params)
    assert.deepEqual(allocation.ids, ids.slice(0, 100))
    await assert.rejects(call('create', { ...params, ports, exit_plan: 'invalid' }), /重新预览/)
    assert.equal((await state()).lines.length, 0)
    await call('create', { ...params, ports, exit_plan: allocation.digest })
    await until(async () => (await state()).lines.every((l) => l.status === '正常'))
    const saved = await state()
    assert.deepEqual(
      saved.lines.map((l) => l.exit_id),
      ids.slice(0, 100),
    )
    assert.deepEqual(
      saved.lines.map((l) => l.port),
      ports,
    )
    const rules = JSON.parse(
      execFileSync(xray, ['api', 'lsrules', '--server=127.0.0.1:' + apiPort], { encoding: 'utf8' }),
    ).rules
    assert.equal(
      new Set(rules.map((r) => r.tag).filter((tag) => tag.startsWith('np-socks-'))).size,
      100,
    )
    await assert.rejects(call('preview', { ...params, count: 1, passed_only: false }), /仅 0 个/)
    await call('socks', {
      id: ids[0],
      name: '已更新',
      host: '127.0.0.1',
      port: fixtures[0].address().port,
      user: 'user0',
      password: 'changed',
    })
    assert.equal((await state()).exits[0].health, null)
    console.log('101 SAVED EXITS, HEALTH, PREVIEW AND 100 DISTINCT XRAY ROUTES OK')
  } finally {
    for (const fixture of fixtures) fixture.close()
  }
}
