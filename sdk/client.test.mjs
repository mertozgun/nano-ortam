import assert from "node:assert/strict"
import { test } from "node:test"
import { Ortam, OrtamError } from "./ortam.js"

const endpoint = "https://machines.test"
const pin = "dev@" + "a".repeat(32)
const other = "dev@" + "b".repeat(32)

test("a handle cannot drift to a replacement or expose credentials", async () => {
  const calls = []
  const api = new Ortam({ endpoint, token: "private", fetch: async (url, init) => {
    assert.equal(init.redirect, "manual")
    assert.equal(new Headers(init.headers).get("authorization"), "Bearer private")
    calls.push([url, JSON.parse(init.body)])
    return Response.json({ computer: other })
  } })
  assert.throws(() => api.computer("dev"))
  assert.throws(() => new Ortam({ endpoint: "http://machines.test", token: "private" }))
  const box = api.computer(pin)
  assert.doesNotMatch(JSON.stringify({ api, box }), /private/)
  await assert.rejects(box.up(), OrtamError)
  await assert.rejects(box.fork("trial"), OrtamError)
  assert.deepEqual(calls, [
    [endpoint + "/up", { computer: pin }],
    [endpoint + "/fork", { computer: pin, name: "trial" }],
  ])
})

test("only a confirmed refusal is busy, even if an intermediary fails", async () => {
  for (const [status, payload, expected] of [
    [503, { error: "busy" }, "busy"],
    [502, { error: "busy" }, "unconfirmed"],
    [503, "busy", "unconfirmed"],
    [302, {}, "unconfirmed"],
    [200, { code: 0 }, "unconfirmed"],
    [200, { error: "busy" }, "unconfirmed"],
    [0, null, "unconfirmed"],
  ]) {
    let count = 0
    const box = new Ortam({ endpoint, token: "private", fetch: async () => {
      count++
      if (!status) throw Error("lost reply")
      return Response.json(payload, { status })
    } }).computer(pin)
    await assert.rejects(box.exec("echo once"), e => e instanceof OrtamError && e.reason === expected)
    assert.equal(count, 1)
  }
})

test("creation and reconnect keep the pin even when a command fails", async () => {
  const calls = []
  const signal = AbortSignal.timeout(2000)
  const api = new Ortam({ endpoint, token: "private", signal, fetch: async (url, init) => {
    assert.equal(init.signal, signal)
    calls.push([url.slice(endpoint.length), JSON.parse(init.body)])
    if (url.endsWith("/exec")) return Response.json({ code: 7, stdout: "", stderr: "hello" })
    return Response.json({ computer: pin })
  } })
  const box = await api.up("dev", { from: other, request: "user-2" })
  const result = await api.computer(box.pin).exec(["cat", "a b"], "input")
  assert.deepEqual(result, { code: 7, stdout: "", stderr: "hello" })
  assert.deepEqual(calls, [
    ["/save", { computer: other, name: "dev", request: "user-2" }],
    ["/up", { computer: pin }],
    ["/exec", { computer: pin, argv: ["cat", "a b"], stdin: "input" }],
  ])
})

test("a failed boot keeps the saved pin, even with a lost or mismatched reply", async () => {
  for (const lost of [true, false]) {
    const api = new Ortam({ endpoint, token: "private", fetch: async url => {
      if (url.endsWith("/save")) return Response.json({ computer: pin })
      if (lost) throw Error("disconnected")
      return Response.json({ error: "unconfirmed", computer: other }, { status: 502 })
    } })
    await assert.rejects(api.up("dev", { from: "base@" + "c".repeat(32), request: "user-2" }),
      { reason: "unconfirmed", pin })
    await assert.rejects(api.create("third"), { reason: "unconfirmed", pin: undefined })
  }
})
