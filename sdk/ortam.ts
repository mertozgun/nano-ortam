type Options = {
  endpoint: string
  token: string
  fetch?: typeof fetch
  signal?: AbortSignal
}

const errors: Record<number, string> = {
  400: "invalid_request", 401: "unauthorized", 404: "missing", 409: "replaced",
  413: "too_large", 503: "busy",
}

export class OrtamError extends Error {
  readonly reason: string
  readonly pin?: string

  constructor(op: string, reason = "unconfirmed", pin?: string) {
    super(`Ortam ${op}: ${reason}`)
    this.reason = reason
    this.pin = pin
  }
}

export function isPin(value: unknown): value is string {
  return typeof value === "string" && /^[a-z0-9_][a-z0-9_.-]{0,127}@[a-f0-9]{32}$/.test(value)
}

type Reply = Record<string, unknown>
type Call = (op: string, body: Reply) => Promise<Reply>
type Config = { cpus: number; memory: number; internet: boolean }

function receipt(op: string, { computer }: Reply, target: string) {
  if (!isPin(computer) || (computer !== target && computer.split("@")[0] !== target))
    throw new OrtamError(op, "unconfirmed", isPin(target) ? target : undefined)
  return computer
}

export class Ortam {
  #call: Call

  constructor({ endpoint, token, fetch: send = fetch, signal }: Options) {
    const url = new URL(endpoint)
    const local = url.protocol === "http:" && ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname)
    if ((!local && url.protocol !== "https:") || url.href !== url.origin + "/" || !token)
      throw Error("Expected an HTTPS or loopback origin and an Ortam token")
    this.#call = async (op, body) => {
      const target = body.name ?? body.computer
      const pin = isPin(target) ? target : undefined
      let response: Response
      let data: unknown
      try {
        response = await send(url.origin + "/" + op, {
          method: "POST",
          redirect: "manual",
          headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
          body: JSON.stringify(body),
          signal,
        })
        data = await response.json()
      } catch {
        throw new OrtamError(op, "unconfirmed", pin)
      }
      if (!data || typeof data !== "object" || Array.isArray(data))
        throw new OrtamError(op, "unconfirmed", pin)
      const reply: Reply = { ...data }
      if (response.status === 200 && !("error" in reply)) {
        if (["write", "suspend", "stop", "delete"].includes(op) && Object.keys(reply).length)
          throw new OrtamError(op, "unconfirmed", pin)
        return reply
      }
      if (response.status === 502 && reply.error === "unconfirmed" && reply.computer && typeof target === "string")
        throw new OrtamError(op, "unconfirmed", receipt(op, reply, target))
      const reason = errors[response.status]
      throw new OrtamError(op, reason === reply.error ? reason : undefined, pin)
    }
  }

  computer(pin: string): Computer {
    return new Handle(this.#call, pin)
  }

  async inspect(target: string): Promise<{ pin: string; state: "stopped" | "suspended" | "claimed"; config: Config }> {
    const reply = await this.#call("inspect", { computer: target })
    const pin = receipt("inspect", reply, target)
    const { state, config } = reply
    if ((state !== "stopped" && state !== "suspended" && state !== "claimed") ||
      !config || typeof config !== "object" ||
      !("memory" in config && typeof config.memory === "number") ||
      !("cpus" in config && typeof config.cpus === "number") ||
      !("internet" in config && typeof config.internet === "boolean")) throw new OrtamError("inspect")
    return { pin, state, config: { memory: config.memory, cpus: config.cpus, internet: config.internet } }
  }

  async create(name: string, { memory, cpus, internet }: Partial<Config> = {}) {
    const reply = await this.#call("create", { name, memory, cpus, internet })
    return this.computer(receipt("create", reply, name))
  }

  async up(name: string, options?: { from: string; request: string }) {
    const source = options ? options.from : (await this.inspect("base")).pin
    const box = await this.computer(source).save(name, options ? options.request : name)
    return box.up()
  }
}

export type Computer = Handle

class Handle {
  readonly pin: string
  readonly name: string
  #root: Call

  constructor(call: Call, pin: string) {
    if (!isPin(pin)) throw Error("Expected NAME@ID")
    this.pin = pin
    this.name = pin.slice(0, pin.indexOf("@"))
    this.#root = call
    Object.freeze(this)
  }

  #call(op: string, body: Reply = {}) {
    return this.#root(op, { computer: this.pin, ...body })
  }

  async up() {
    receipt("up", await this.#call("up"), this.pin)
    return this
  }

  async save(name: string, request: string): Promise<Computer> {
    const reply = await this.#call("save", { name, request })
    return new Handle(this.#root, receipt("save", reply, name))
  }

  async fork(name: string): Promise<Computer> {
    const reply = await this.#call("fork", { name })
    return new Handle(this.#root, receipt("fork", reply, name))
  }

  async exec(command: string | readonly string[], stdin = "") {
    const argv = typeof command === "string" ? ["sh", "-c", command] : command
    const { code, stdout, stderr } = await this.#call("exec", { argv, stdin })
    if (typeof code !== "number" || !Number.isInteger(code) || code < 0 || code > 255 ||
        typeof stdout !== "string" || typeof stderr !== "string") throw new OrtamError("exec")
    return { code, stdout, stderr }
  }

  async read(path: string) {
    const { data } = await this.#call("read", { path })
    if (typeof data !== "string") throw new OrtamError("read")
    return data
  }

  async write(path: string, data: string) { await this.#call("write", { path, data }) }
  async suspend() { await this.#call("suspend") }
  async stop() { await this.#call("stop") }
  async delete() { await this.#call("delete") }
}
