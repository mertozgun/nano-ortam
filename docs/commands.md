# CLI and configuration

Run `ortam --version` to check your version and `ortam --help` for command syntax.

In `ortam up NAME`, replace `NAME` with a name you choose, like `dev`. Use 1–128 lowercase ASCII letters, digits, dots, underscores, or hyphens. Names can't start with a dot or hyphen. To address an existing computer, you can pin its identity with `NAME@ID`. Creation targets take a new name.

## Choose a server

From your [laptop](deploy.md#work-from-your-laptop), run `ortam connect box` with your SSH alias. Use `ortam connect` to see the saved alias or `ortam disconnect` to forget it. These settings apply across terminals in your account.

## Install or upgrade

Follow [server setup](install.md) for a fresh host. The installer runs `ortamd install s3://BUCKET/PREFIX` and sets up both commands. For a [planned upgrade](deploy.md#upgrade-or-change-the-pool), run the new server binary directly.

`ortamd status` checks storage and lists active computers. Check the API separately with `systemctl is-active ortam-api`. All `ortamd` commands run on the machine where you type them.

## Call from an app

On your laptop, `ortam mcp NAME@ID` gives [one chat](mcp.md) a guest shell and desktop screenshots. It requires the full computer ID.

Use `ortam api OPERATION < request.json` or run `ortamd serve TOKEN_FILE [PORT]` for loopback HTTP. Both use the same [requests and replies](api.md).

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
ortam desktop NAME watch|control|install|start|screen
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
ortamd import NAME IMAGE.qcow2
ortamd recover NAME TOKEN
ortamd pack NEW_DIRECTORY
```

- `import` creates a stopped computer from a compatible image. Use the [prepared Debian image](install.md) for `base`.
- `recover` gives up execution state and returns to a confirmed disk. **[Isolate the old writer first](operations.md).**
- `pack` copies retained data to a new directory. [Stop all writers first](storage.md#reclaim-space).

Run `import` and `pack` on a host with direct storage access and no pool configured.

## Configuration

The [installer](install.md) records settings for the server account. The table also covers direct use of the downloaded binary.

| Variable | Use |
| --- | --- |
| `ORTAM_HOME` | Private working directory, mode 700. Defaults to `~/.nano-ortam`. |
| `ORTAM_STORE` | Filesystem path or `s3://bucket/prefix`. Defaults to `$ORTAM_HOME/store`. |
| `ORTAM_KEY_FILE` | Path to the encryption key. Defaults to `$ORTAM_HOME/key`. Override both store and key together. |
| `ORTAM_CONTROLLER` | Override the saved SSH alias for a command, e.g. `ORTAM_CONTROLLER=box ortam ls`. |
| `ORTAM_POOL` | Comma-separated SSH aliases on the first server. A dot means this host. |
| `ORTAM_PREVIEW_PATH` | Suffix appended to the printed preview URL. The desktop helper uses it. |
| `AWS_ENDPOINT_URL_S3`, `AWS_REGION` | S3 endpoint and signing region. Use HTTPS. HTTP works only on localhost or `127.0.0.1`. |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | Credentials for [S3 storage](storage.md#use-s3). |
| `AWS_SESSION_TOKEN` | Temporary S3 session token. Live computers reject it. |

Set `ORTAM_RUNNER` when [installing a second server](deploy.md#add-a-second-server) or [draining it after host loss](storage.md#replace-a-server). Ortam supplies the runner identity and `ORTAM_FLEET_STORE` for each request.
