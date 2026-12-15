# Give each user a computer

Your app can give Ada a copy of a course environment and bring her back to the same files tomorrow. Keep the full ID Ortam returns. Names can be reused.

Using Node or a Worker? [Start with the TypeScript client](typescript.md).

## Call Ortam locally

With Ortam v0.21 or later and a [stopped base computer](install.md), run this on the controller. No server setup is needed.

```python
import json
import subprocess

def call(op, **body):
    result = subprocess.run(
        ["ortam", "api", op], input=json.dumps(body), text=True, capture_output=True
    )
    reply = json.loads(result.stdout)
    if result.returncode:
        raise RuntimeError(reply)
    return reply

course = call("inspect", computer="base")["computer"]
lab = call("save", computer=course, name="lab-42", request="enrollment-42")
call("up", **lab)
print(call("exec", **lab, argv=["pwd"]))
```

For a real enrollment, store the course ID, destination name and request key **before** calling `save`. If the reply gets lost, repeat those exact inputs. Ortam returns the same copy even if Ada has edited it or the course has disappeared. Once you have the copy ID, store it and use `up` whenever Ada returns.

## Call the same API over HTTP

Use this when the app runs elsewhere. On the controller, create a private token file once and keep it for restarts.

```sh
token=$(mktemp)
openssl rand -hex 32 > "$token"
ortam serve "$token"
```

The listener binds to `127.0.0.1:7744`. Pass a port after the file to change it. Use a private SSH tunnel for a remote backend. **Anyone with the token and access to the listener controls every computer in this deployment.** Keep it out of browsers and guests. This API assumes one trusted team.

Send the same JSON object to `POST /<operation>` with `Authorization: Bearer <token>`, `Content-Type: application/json` and a content length. For a working Rust client, see `examples/notebook.rs` in the repository.

Keep the connection pool small and close idle connections. In v0.22 the listener serves up to 64 open connections, including idle ones. Another 256 can wait before the listener drops new connections. The six command and file slots are a separate limit.

## Operations

Only `inspect` accepts a bare name for an existing computer. Everywhere else, `computer` means the full `NAME@ID`. Requests address one computer at a time.

| Operation | Fields | Success |
| --- | --- | --- |
| `inspect` | `computer`, optional `live: true` | `computer`, `state`, `config` and [live status](commands.md#inspect-a-computer) if requested |
| `create` | New `name`, optional `memory` in MiB, `cpus`, `internet` | Starts from base and returns `computer` |
| `save` | Stopped `computer`, new `name`, stable `request` key | Returns the copy's `computer` without starting it |
| `fork` | `computer`, new `name` | Starts a child and returns its `computer` |
| `up` | `computer` | Starts or resumes it if needed and returns `computer` |
| `exec` | Running `computer`, `argv` array, optional `stdin` | `code`, `stdout`, `stderr` |
| `read` | Running `computer`, `path` | `data` |
| `write` | Running `computer`, `path`, `data` | `{}` |
| `suspend`, `stop`, `delete` | `computer` | `{}` |

Strings use UTF-8. Add `"encoding":"base64"` to encode file contents or all three command streams as base64. The JSON request and each raw output stream have a 12 MiB limit. Use the [CLI](access.md) for streaming and terminals.

## When a call fails

A successful API call returns HTTP 200 or local exit zero. For `exec`, check `code` separately. It comes from `ortam exec`, so a connection failure can look like a program failure. Losing the connection doesn't cancel the work.

| HTTP | JSON `error` | What to do |
| --- | --- | --- |
| 400, 401, 413 | `invalid_request`, `unauthorized`, `too_large` | Fix the request or access before trying again. |
| 404, 409 | `missing`, `replaced` | Inspection found no computer or a different ID. Don't adopt a replacement. |
| 503 | `busy` | Six file or command operations are in progress. This request didn't start. |
| 502 | `unconfirmed` | Inspect the returned ID if present. A conflict, lost connection or oversized output can leave the outcome unknown. |

Local errors return a nonzero status. If either transport loses the reply, check the computer and your own application records before repeating work. Only `save` has a request key. Replaying a command can repeat external effects.
