import { readFileSync } from "node:fs"
import { Ortam } from "ortam"

const [action, ...args] = process.argv.slice(2)
const [target, fileOrName] = args
const arity = { up: [1], fork: [2], run: [1, 2], read: [1], preview: [1] }
if (!Object.hasOwn(arity, action) || !arity[action].includes(args.length) || args.includes("")
    || !process.env.ORTAM_ENDPOINT || !process.env.ORTAM_TOKEN_FILE) {
  console.error(`Set ORTAM_ENDPOINT and ORTAM_TOKEN_FILE, then run node playground.mjs with
  up NAME|PIN            Create or resume. Keep the printed pin for later commands.
  fork PIN NAME          Print the independent copy's pin.
  run PIN [LOCAL.py]     Optionally replace main.py, then run it. Print HTML to stdout.
  read PIN               Print main.py.
  preview PIN            Serve the last successful output.

Open a terminal with ortam exec PIN. After desktop setup, run
ortam desktop PIN watch or ortam desktop PIN control in a separate terminal.`)
  process.exit(action === "--help" ? 0 : 2)
}

const api = new Ortam({
  endpoint: process.env.ORTAM_ENDPOINT,
  token: readFileSync(process.env.ORTAM_TOKEN_FILE, "utf8").trim(),
})

const box = action === "up" && !target.includes("@")
  ? await api.up(target)
  : await api.computer(target).up()

if (action === "up") {
  console.log(box.pin)
} else if (action === "fork") {
  console.log((await box.fork(fileOrName)).pin)
} else if (action === "read") {
  process.stdout.write(await box.read("main.py"))
} else if (action === "run") {
  if (fileOrName) await box.write("main.py", readFileSync(fileOrName, "utf8"))
  const result = await box.exec("mkdir -p site && python3 main.py")
  process.stderr.write(result.stderr)
  process.stdout.write(result.stdout)
  if (result.code === 0) await box.write("site/index.html", result.stdout)
  process.exitCode = result.code
} else {
  const result = await box.exec(["bash", "-ec", `
    set -o pipefail
    test -f site/index.html || { echo "Run main.py first" >&2; exit 1; }
    systemctl --user is-active --quiet playground || systemd-run --user --quiet \\
      --collect --unit=playground --service-type=exec \\
      python3 -m http.server 8000 --bind 127.0.0.1 --directory site
    curl -qfsS --retry 5 --retry-connrefused --retry-delay 1 http://127.0.0.1:8000/ | cmp - site/index.html
    systemctl --user is-active --quiet playground
  `])
  if (result.code) throw Error(result.stderr || "Could not serve the page on port 8000")
  console.log(`ortam preview ${box.pin} 8000`)
}
