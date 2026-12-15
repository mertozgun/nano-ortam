import assert from "node:assert/strict"
import { randomUUID } from "node:crypto"
import { test } from "node:test"
import { setTimeout as delay } from "node:timers/promises"
import { command } from "./process.js"

test("invalid handles and cursors never reach the guest", async () => {
  const box = { exec: () => assert.fail() }
  assert.throws(() => command(box, "../anything"), /UUID/)
  const job = command(box, randomUUID())
  for (const offset of [-1, 0.1, 2 ** 53, NaN]) {
    await assert.rejects(job.poll(offset), RangeError)
  }
})

test("poll advances by raw bytes and rejects incomplete or oversized pages", async () => {
  const poll = stdout => command({
    exec: async () => ({ code: 0, stdout, stderr: "" }),
  }, randomUUID()).poll(17)
  assert.deepEqual(await poll("running\nAP8="), {
    state: "running", output: Uint8Array.of(0, 255), next: 19,
  })
  await assert.rejects(poll("0"), /invalid command reply/)
  await assert.rejects(poll("256\n"), /invalid exit code/)
  await assert.rejects(poll("0\n" + Buffer.alloc(65537).toString("base64")), /invalid output size/)
})

test("a failed exec cannot be mistaken for an exit code", async () => {
  const script = "echo ünique"
  const job = command({ exec: async (argv, stdin) => {
    assert(!argv.join(" ").includes(script))
    if (stdin !== undefined) assert.equal(stdin, script)
    return { code: 255, stdout: "0\n", stderr: "connection lost" }
  } }, randomUUID())
  await assert.rejects(job.start(script), /connection lost/)
  await assert.rejects(job.poll(), /connection lost/)
  await assert.rejects(job.kill(), /connection lost/)
})

export async function testProcess(computer) {
  const id = randomUUID()
  const disconnected = command({ exec: async (...args) => {
    const result = await computer.exec(...args)
    assert.equal(result.code, 0, result.stderr)
    throw Error("lost reply")
  } }, id)
  await assert.rejects(disconnected.start(
    "head -c 65535 /dev/zero; printf '\\377✓' >&2; exit 23"
  ), /lost reply/)

  const job = command(computer, id)
  let page = await job.poll()
  for (let i = 0; i < 50 && page.state === "running"; i++) {
    await delay(100)
    page = await job.poll()
  }
  assert.equal(page.state, "exited")
  assert.equal(page.code, 23)
  assert.equal(page.next, 65536)
  assert.deepEqual(Buffer.from(page.output), Buffer.concat([Buffer.alloc(65535), Buffer.of(255)]))
  await assert.rejects(job.start("echo duplicate"))
  const last = await job.poll(page.next)
  assert.equal(last.next, 65539)
  assert.deepEqual(last.output, new TextEncoder().encode("✓"))
  assert.equal((await job.poll(last.next)).output.length, 0)

  const sleeper = command(computer, randomUUID())
  assert.equal((await sleeper.poll()).state, "unknown")
  await sleeper.start("sleep 60")
  assert.equal((await sleeper.poll()).state, "running")
  await command(computer, sleeper.id).kill()
  assert.equal((await sleeper.poll()).state, "unknown")
}
