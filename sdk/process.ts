import type { Computer } from "./ortam.js"

export type Poll = { output: Uint8Array, next: number } & (
  | { state: "running" | "unknown" }
  | { state: "exited", code: number }
)

const start = `
umask 077
dir="$HOME/.$1"
mkdir "$dir"
cat > "$dir/script"
test "$(wc -c < "$dir/script")" -eq "$2" || { echo "incomplete script" >&2; exit 1; }
systemd-run --user --quiet --service-type=exec --expand-environment=no --unit="$1" sh -c '
  sh "$1/script" > "$1/output" 2>&1
  echo $? > "$1/code.tmp" && mv "$1/code.tmp" "$1/code"
' sh "$dir"
`

const pageSize = 65536
const poll = `
dir="$HOME/.$1"
if test ! -f "$dir/code" && systemctl --user is-active --quiet "$1"; then
  echo running
elif test -f "$dir/code"; then
  cat "$dir/code"
else
  echo unknown
fi
if test -f "$dir/output"; then
  dd if="$dir/output" iflag=skip_bytes skip="$2" bs=${pageSize} count=1 status=none | base64 -w0
fi
`

export function command(computer: Computer, id: string) {
  if (!/^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(id)) {
    throw new TypeError("expected a command UUID")
  }
  const unit = "ortam-" + id.toLowerCase()

  async function run(argv: string[], stdin?: string) {
    const { code, stdout, stderr } = await computer.exec(argv, stdin)
    if (code !== 0) throw Error(stderr.trim() || `command control failed (${code})`)
    return stdout
  }

  return {
    id,
    async start(script: string) {
      const size = new TextEncoder().encode(script).length
      await run(["sh", "-ec", start, "sh", unit, String(size)], script)
    },
    async poll(offset = 0): Promise<Poll> {
      if (!Number.isSafeInteger(offset) || offset < 0) throw new RangeError("invalid byte offset")
      const reply = await run(["bash", "-eo", "pipefail", "-c", poll, "bash", unit, String(offset)])
      const [state, data, extra] = reply.split("\n")
      if (!state || data === undefined || extra !== undefined) throw Error("invalid command reply")
      const bytes = atob(data)
      const next = offset + bytes.length
      if (bytes.length > pageSize || !Number.isSafeInteger(next)) throw Error("invalid output size")
      const output = Uint8Array.from(bytes, c => c.charCodeAt(0))
      if (state === "running" || state === "unknown") return { state, output, next }
      if (!/^\d{1,3}$/.test(state) || +state > 255) throw Error("invalid exit code")
      return { state: "exited", code: +state, output, next }
    },
    async kill() {
      await run(["systemctl", "--user", "stop", unit])
    },
  }
}
