# CLI and configuration

This reference covers the v0.21.0 candidate. Run `ortam --version` to check your version and `ortam --help` for command syntax.

In `ortam up NAME`, replace `NAME` with a name you choose, like `dev`. Use 1–128 lowercase ASCII letters, digits, dots, underscores, or hyphens. Names can't start with a dot or hyphen. To address an existing computer, you can pin its identity with `NAME@ID`. Creation targets take a new name.

## Call from an app

Use `ortam api OPERATION < request.json` or run `ortam serve TOKEN_FILE [PORT]` for loopback HTTP. Both use the same [requests and replies](api.md).

## Start and stop

```text
ortam up NAME [--new] [--memory MiB] [--cpus N] [--internet | --offline] [--json]
ortam suspend NAME
ortam stop NAME
ortam delete NAME[@ID] ...
```

`up` starts, resumes, or checks an existing session. New computers use the stopped `base` disk. By default they get 1,024 MiB RAM, two virtual CPUs, and restricted networking. Settings persist.

- `--memory` accepts even numbers from 512 to 65,536 MiB. `--cpus` accepts 1–64. Set these on a new or stopped computer.
- `--internet` allows outbound access, including private services reachable from the host. `--offline` restricts it. Change policy on boot, wake, or fork. A running computer must first stop or suspend.
- `--new` creates a computer only if the name is free. It rejects pinned names and existing computers, even when stopped.
- `--json` prints one object with `name` and `id` on success. Use `NAME@ID` for later requests. If startup fails, check `inspect` before retrying. The computer may already exist.

`suspend` retains processes. `stop` retains files. Each is safe to repeat in its own final state. To shut down a suspended computer cleanly, wake it first.

`delete` ends live sessions and retires names. Missing names succeed. A pinned delete refuses a replacement. Multiple deletions can partly succeed. [Reclaim space separately](storage.md#reclaim-space).

## Inspect a computer

```text
ortam ls
ortam ps
ortam inspect NAME [--live]
```

`ls` prints stored names, one per line. `ps` asks runners for live sessions. Each row has a name, MiB, CPU count, and status separated by tabs. Check the exit status. A failed pool query can print partial results.

`inspect` returns one JSON object. A missing computer gives an error.

| Field | Meaning |
| --- | --- |
| `name`, `id` | Reusable name and a 32-digit hexadecimal ID for this lifetime. |
| `state` | `stopped`, `suspended`, or `claimed`. A claim reserves a writer. Use `ps` to check whether it's running. |
| `config` | `memory` in MiB, `cpus`, and the `internet` boolean. |
| `revision` | Stored version. This can change while the ID stays the same. |
| `runner` | Pool runner alias when recorded, otherwise `null`. |
| `recovery` | Token for [disk recovery](operations.md) or `null` when stopped. |

`--live` adds a `live` field. For a claimed computer it checks only the recorded runner. The value is `running`, `starting`, `unconfirmed`, `stopping`, or `unsaved`. If Ortam cannot verify the runner, the value is `unknown`. Stopped and suspended computers return `null`.

A missing name or a mismatched ID gives a nonzero exit status and an object with `name` and `error` (`missing` or `replaced`). Other failures can leave stdout empty.

## Work in a running computer

```text
ortam exec NAME
ortam exec NAME [--tty] -- COMMAND ...
ortam read NAME PATH
ortam write NAME PATH < FILE
ortam preview NAME PORT
```

With no command, `exec` joins tmux or opens a temporary shell. `--tty` requests a terminal for a command when stdin is a terminal. Otherwise stdin carries bytes.

`read` streams a file to stdout. `write` replaces a file from stdin. `preview` prints a local URL and forwards connections to guest loopback on TCP port 1–65,535. [Examples and disconnect behavior](access.md).

## Copy a computer

```text
ortam save NAME[@ID] COPY [--json]
ortam save NAME@ID COPY --request KEY [--json]
ortam fork NAME [--internet | --offline] CHILD ... [--json]
```

Without `--request`, `save` makes a stopped disk copy of a running, suspended, or stopped computer. With `--json`, success prints one object with the copy's `name` and `id`. Use `COPY@ID` for later requests. If `COPY` already exists, the command fails and leaves stdout empty.

`fork` starts one or more independent children, including memory when the parent is running or suspended. Children inherit settings unless you override networking. [Compare the outcomes](lifecycle.md).

If any child name is already in use, `fork` skips all children. After the name checks pass, some children can start even if others fail.

`fork --json` writes one JSON object per child to stdout in any order. Success includes `name` and `id`. An `error` means the child was skipped or startup is unconfirmed. If the error includes an ID, check `inspect NAME@ID` before retrying.

Any failure gives a nonzero exit status. Invalid arguments, a failed parent capture, or a lost connection can leave some or all results missing.

## Give each user a computer

Suppose a course gives every student a copy of the same stopped computer. Store its full `NAME@ID` as `COURSE`. Pick a unique destination and a stable request key before the first call.

```sh
ortam save "$COURSE" lab-42 --request enrollment-42 --json
```

If the connection drops, repeat that exact command. The first successful copy wins. Ortam returns its original ID, even if the course computer has since changed or disappeared. The student's edits and running processes stay as they are. Store the returned `name@id` and use it to start or join the computer.

The key follows the same syntax as a name. Ortam checks it together with the source pin and destination. Another request or an unrelated computer at that destination causes an error. After deletion, use a fresh destination for a new enrollment. A [packed store](storage.md#reclaim-space) keeps a small marker for each retired request destination.

This guarantee applies only to creating the disk copy. A lost `exec` reply can mean the command ran. Check the application result before repeating any work.

## Keep edits only on success

```text
ortam run NAME [--discard] [--internet | --offline] -- COMMAND ...
```

`run` boots a stopped computer privately for one command. A successful command publishes its disk changes if the original revision still holds. A failure drops the private disk. `--discard` drops it even on success. Network flags apply to that job only.

Two jobs can both execute before one loses its commit. Jobs don't appear in `ps`. Deleting the name prevents a late commit but can't cancel the job or undo external effects.

`exec` and `run` normally return the command's exit code. `run` can return 125 for an Ortam error. SSH can return 255. Guest programs can return those codes too. [Check the result](agents.md#handle-an-interrupted-request) before retrying.

## Maintain storage

```text
ortam import NAME IMAGE.qcow2
ortam recover NAME TOKEN
ortam pack NEW_DIRECTORY
```

- `import` creates a stopped computer from a compatible image. Use the [verified Debian image](install.md#import-debian-once) for `base`.
- `recover` gives up execution state and returns to a confirmed disk. **[Isolate the old writer first](operations.md).**
- `pack` copies retained data to a new directory. [Stop all writers first](storage.md#reclaim-space).

Run `import` and `pack` on a host with direct storage access and no pool configured.

## Configuration

Set these in the environment where Ortam runs. Remote hosts need these values in noninteractive SSH sessions. Leave the variables unset for [one local host](install.md).

| Variable | Use |
| --- | --- |
| `ORTAM_HOME` | Private working directory, mode 700. Defaults to `~/.nano-ortam`. |
| `ORTAM_STORE` | Filesystem path or `s3://bucket/prefix`. Defaults to `$ORTAM_HOME/store`. |
| `ORTAM_KEY_FILE` | Path to the encryption key. Defaults to `$ORTAM_HOME/key`. Override both store and key together. |
| `ORTAM_CONTROLLER` | SSH destination on the client. |
| `ORTAM_POOL` | Comma-separated runner aliases on a controller. |
| `ORTAM_PREVIEW_PATH` | Suffix appended to the printed preview URL. The desktop helper uses it. |
| `AWS_ENDPOINT_URL_S3`, `AWS_REGION` | S3 endpoint and signing region. Use HTTPS. HTTP works only on localhost or `127.0.0.1`. |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | Credentials for [S3 storage](storage.md#use-s3). |
| `AWS_SESSION_TOKEN` | Temporary S3 session token. Live computers reject it. |

The controller supplies `ORTAM_RUNNER` and `ORTAM_FLEET_STORE` internally. Leave both unset. `desktop.sh` uses `BIN` to override the path to `ortam`.
