import assert from "node:assert/strict"
import { execFileSync, spawn } from "node:child_process"
import { randomBytes } from "node:crypto"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { connect } from "node:net"
import { tmpdir } from "node:os"
import { createInterface } from "node:readline"
import { resolve } from "node:path"
import { test } from "node:test"
import { Ortam } from "../sdk/ortam.js"
import { testProcess } from "../sdk/process.test.mjs"

test("a backend can return to its own computer", async t => {
  const dir = mkdtempSync(tmpdir() + "/ortam-http-")
  const env = {
    PATH: process.env.PATH, HOME: dir, ORTAM_HOME: dir + "/home",
    ORTAM_STORE: dir + "/store", ORTAM_KEY_FILE: dir + "/key",
  }
  const cli = (...args) => execFileSync("ortam", args, { env, encoding: "utf8" })
  const token = randomBytes(32).toString("hex")
  writeFileSync(dir + "/token", token, { mode: 0o600 })
  writeFileSync(env.ORTAM_KEY_FILE, randomBytes(32).toString("hex"))
  const image = process.env.IMAGE
  if (!image) execFileSync("qemu-img", ["create", "-f", "qcow2", dir + "/disk", "8M"])
  cli("server", "import", "base", image ? resolve(image) : dir + "/disk")
  const server = spawn("ortam", ["server", "serve", dir + "/token", "0"],
    { env, stdio: ["ignore", "pipe", "inherit"] })
  t.after(() => {
    server.kill()
    for (const name of cli("ls").trim().split("\n").filter(Boolean)) cli("delete", name)
    assert.equal(cli("ps"), "")
    rmSync(dir, { recursive: true })
  })
  const { value: url } = await createInterface({ input: server.stdout })[Symbol.asyncIterator]().next()
  assert.match(url, /^http:\/\/127\.0\.0\.1:\d+$/)
  async function post(op, body, expected = 200, key = token) {
    const response = await send(op, body, key)
    const result = await response.json()
    assert.equal(response.status, expected, JSON.stringify(result))
    return result
  }
  function send(op, body, key = token) {
    return fetch(url + "/" + op, {
      method: "POST", headers: { authorization: "Bearer " + key, "content-type": "application/json" },
      body: JSON.stringify(body),
    })
  }
  await post("inspect", { computer: "base" }, 401, "wrong")
  await post("inspect", ["base"], 400)
  await post("inspect", { computer: "unknown" }, 404)
  await post("import", { name: "no" }, 400)
  await post("delete", { computer: "base" }, 400)
  const api = new Ortam({ endpoint: url, token })
  const base = await post("inspect", { computer: "base" })
  assert.equal((await api.inspect("base")).pin, base.computer)
  function local(op, body) {
    return JSON.parse(execFileSync("ortam", ["api", op], { env, input: JSON.stringify(body), encoding: "utf8" }))
  }
  assert.deepEqual(local("inspect", { computer: "base" }), base)
  assert.equal(base.state, "stopped")
  assert.equal("live" in base, false)
  assert.deepEqual(await post("inspect", { computer: base.computer, live: true }), { ...base, live: null })
  assert.equal("recovery" in base, false)
  const request = { computer: base.computer, name: "dev", request: "student-42" }
  await post("save", { ...request, name: "--help" }, 400)
  await post("save", { ...request, extra: true }, 400)
  await post("save", { ...request, computer: "base" }, 400)
  await post("save", { ...request, request: null }, 400)
  await post("fork", request, 400)
  const [first, second] = await Promise.all([post("save", request), post("save", request)])
  const { computer } = first
  assert.match(computer, /^dev@[a-f0-9]{32}$/)
  assert.deepEqual(first, second)
  assert.deepEqual(local("save", request), first)
  const dev = await api.computer(base.computer).save("dev", request.request)
  assert.equal(dev.pin, computer)
  await post("save", { ...request, request: "other" }, 502)
  await post("exec", { computer, argv: [] }, 400)
  await post("write", { computer, path: "f" }, 400)
  if (image) {
    const config = { memory: 1536, cpus: 1, internet: true }
    const created = await post("create", { name: "configured", ...config })
    assert.deepEqual((await post("inspect", created)).config, config)
    await post("stop", created)
    await post("delete", created)
  }
  await post("delete", { computer: base.computer })
  if (image) {
    const starts = await Promise.all([post("up", first), post("up", first), post("up", first)])
    assert.deepEqual(starts, [first, first, first])
    const script = dir + "/main.py"
    writeFileSync(script, "print('playground')")
    const runExample = execFileSync(process.execPath, ["sdk/playground.mjs", "run", computer, script], {
      env: { ...env, ORTAM_ENDPOINT: url, ORTAM_TOKEN_FILE: dir + "/token" }, encoding: "utf8",
    })
    assert.equal(runExample, "playground\n")
    await testProcess(dev)
    await dev.write("hello", "one")
    assert.equal((await dev.exec("cat hello")).stdout, "one")
    const file = { computer, path: "file with spaces", encoding: "base64" }
    const data = randomBytes(65536).toString("base64")
    await post("write", { ...file, data })
    assert.deepEqual(await post("read", file), { data })
    assert.deepEqual(local("read", file), { data })
    await post("write", { ...file, data: "!" }, 400)
    assert.deepEqual(await post("read", file), { data })
    const socket = connect(Number(new URL(url).port), "127.0.0.1")
    const partial = JSON.stringify({ ...file, data: data.slice(0, 4096) })
    socket.end([
      "POST /write HTTP/1.1", "Host: localhost", "Authorization: Bearer " + token,
      "Content-Type: application/json", "Content-Length: " + (partial.length + 1), "", partial,
    ].join("\r\n"))
    let reply = ""
    for await (const chunk of socket) reply += chunk
    assert.match(reply, /^HTTP\/1\.1 400 /)
    assert.deepEqual(await post("read", file), { data })

    const run = { computer, argv: ["sh", "-c", 'cat; printf %s "$1" >&2', "trial", "a b"], stdin: "hello" }
    assert.deepEqual(await post("exec", run), { code: 0, stdout: "hello", stderr: "a b" })
    assert.equal((await post("exec", { computer, argv: ["sh", "-c", "exit 75"] })).code, 75)
    const held = { computer, argv: ["timeout", "20", "sh", "-c", "until test -e release; do sleep .1; done"] }
    const jobs = Array.from({ length: 7 }, () => send("exec", held))
    const busy = await Promise.race(jobs)
    assert.equal(busy.status, 503)
    assert.deepEqual(await busy.json(), { error: "busy" })
    assert.equal((await post("inspect", first)).computer, computer)
    cli("exec", computer, "--", "touch", "release")
    const replies = await Promise.all(jobs)
    for (const response of replies.filter(r => r !== busy)) {
      assert.equal(response.status, 200)
      assert.equal((await response.json()).code, 0)
    }
    await post("suspend", first)
    assert.deepEqual(await post("save", request), first)
    const fork = await post("fork", { computer, name: "trial" })
    assert.equal((await post("inspect", first)).state, "suspended")
    await post("write", { ...fork, path: file.path, data: "edited" })
    await post("up", first)
    assert.deepEqual(await post("read", file), { data })
    await post("stop", first)
  }
  assert.deepEqual(await post("save", request), first)
  await post("delete", first)
  await post("save", request, 502)
  cli("server", "import", "dev", image ? resolve(image) : dir + "/disk")
  await post("delete", first, 502)
  await post("inspect", first, 409)
  await assert.rejects(api.inspect(dev.pin), { reason: "replaced" })
  await assert.rejects(dev.delete(), { reason: "unconfirmed" })
  assert.notEqual((await post("inspect", { computer: "dev" })).computer, computer)
})
