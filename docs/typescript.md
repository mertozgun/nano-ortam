# Give your agent a computer

Your agent writes a program. You try a different idea in a fork. Both of you can come back tomorrow and pick up where you left off.

On your backend, connect to the [Ortam HTTP API](api.md#call-the-same-api-over-http). Use a private connection to the controller. The token controls every computer on it. Keep it out of browsers, guest files and agent prompts.

## Run a program

With Node 24, install the client in your project. It uses the built-in `fetch` and has no runtime dependencies.

```sh
npm install https://github.com/mertozgun/nano-ortam/releases/download/v0.23.0/ortam-0.23.0.tgz
export ORTAM_ENDPOINT=http://127.0.0.1:7744
export ORTAM_TOKEN_FILE="$HOME/.nano-ortam/token"
```

Save this as `start.mjs` and run `node start.mjs`. Start with a free name and the [stopped base image](install.md).

```js
import { readFileSync } from "node:fs"
import { Ortam } from "ortam"

const api = new Ortam({
  endpoint: process.env.ORTAM_ENDPOINT,
  token: readFileSync(process.env.ORTAM_TOKEN_FILE, "utf8").trim(),
})

const dev = await api.up("lab")
console.log(dev.pin)
await dev.write("main.py", "print(6 * 7)\n")
const result = await dev.exec(["python3", "main.py"])
if (result.code) throw Error(result.stderr)
console.log(result.stdout.trim())
```

You'll see the computer's full ID and `42`. Keep that ID (the pin). Running the script again rewrites the file. To return to your edits, use `await api.computer(pin).up()` instead.

Use an argument array for user-supplied values. A string like `dev.exec("ls | sort")` runs in a shell. Check the exit code even if the request succeeded.

## Come back after a disconnect

For a personal sandbox, `api.up("lab")` copies the current stopped `base` using `lab` as its request key, then starts the copy. Repeating it works while the base ID stays the same. It refuses to adopt a different computer with that name.

For an app, choose the source once with `(await api.inspect("base")).pin`. Store that pin, a unique sandbox name and a stable request key with the assignment before making the first copy. Use lowercase letters, digits and hyphens, starting with a letter.

```js
const lab = await api.computer(sourcePin).save(name, request)
await savePinForUser(lab.pin)
await lab.up()
```

Your app supplies `savePinForUser` and decides who can use the computer. If the save reply gets lost, repeat the same save. If startup fails, use the saved pin. When your app already has a pin, skip the copy entirely. The combined call `api.up(name, { from: sourcePin, request })` also returns the pin on a startup error as `error.pin`.

An `OrtamError` with `reason === "busy"` means the request didn't start. A lost reply means `unconfirmed`. A command may already have run. Never replay it blindly. Only the stopped copy has a request key. See [API errors](api.md#when-a-call-fails).

## Try two implementations

The package includes a [Python playground](https://github.com/mertozgun/nano-ortam/blob/v0.23.0/sdk/playground.mjs). Each successful run updates a page you can preview. Try these in the same project with two unused names.

```sh
play() { node node_modules/ortam/playground.mjs "$@"; }
a=$(play up first)
echo 'print("<h1>One</h1>")' > first.py
play run "$a" first.py
b=$(play fork "$a" second)
echo 'print("<h1>Two</h1>")' > second.py
play run "$b" second.py
play read "$a"
play preview "$b"
```

The original still says `One`. Run the printed [preview command](access.md#preview-an-app) on a laptop with controller access. You'll see `Two`. For a terminal in the fork, run `ortam exec "$b"`. If you installed a [desktop](desktop.md), choose `watch` to observe or `control` to type. These are tools for trusted operators. The SDK doesn't issue public links or grant tenants access.

Keep the pin of the winner. To discard the other computer, call `await api.computer(losingPin).delete()`. A fork can duplicate live processes. Pause work that sends messages or changes external systems before forking.

## Follow a long command

Use the optional helper on Ortam's Debian image. Save the computer pin and a fresh `crypto.randomUUID()` in your app before launch.

```js
import { command } from "ortam/process"

const job = command(dev, id)
await job.start("python3 main.py")
```

After a disconnect, rebuild the handle from those two values. Skip `start`. Read up to 64 KiB of combined output at a time. A cursor counts bytes. Start at zero or the last byte position your app saved.

```js
const current = command(api.computer(pin), id)
let offset = 0
for (;;) {
  const page = await current.poll(offset)
  process.stdout.write(page.output)
  offset = page.next
  if (page.output.length) continue
  if (page.state === "exited") {
    console.log("Exit code", page.code)
    break
  }
  if (page.state === "unknown") throw Error("No confirmed result")
  await new Promise(resolve => setTimeout(resolve, 1000))
}
```

Linux runs the script under the guest user's systemd. The private directory `~/.ortam-<uuid>` holds the script, log and result, and blocks a second start with that ID while it exists. Logs grow on the guest disk. Keep secrets out of scripts. Use `await current.kill()` to stop the unit. A killed or interrupted process can leave the result unknown.

Use `await dev.suspend()` to keep running processes and `await dev.stop()` to keep only files. Both return with `await dev.up()`. See [lifecycle](lifecycle.md) for what happens to open connections.
