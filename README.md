# nano Ortam

Give an agent a Linux computer with a permanent name. Join it, leave it running or put it away. [Set up Ortam](#first-run) once.

```sh
ortam up dev --internet
ortam exec dev
# Exit the shell or detach from tmux.
ortam suspend dev
ortam fork dev --offline trial
ortam delete trial
ortam up dev
```

The second `up` continues the same Linux session, even on a different compatible runner. Reconnect with `ortam exec dev`. Use `stop dev` when you only need files. Use `ortam ls` to find computers and saves. Use `ortam ps` to see what’s running.

## Join a running computer

| I want to | Command |
| --- | --- |
| Run a tool and get its exit status | `ortam exec dev -- python3 test.py` |
| Copy bytes in or out | `ortam write dev report < report` or `ortam read dev report > copy` |
| Join the shared shell | `ortam exec dev` |
| Open a new client of a running app | `ortam preview dev 8000` |
| See the agent’s existing screen | `sh desktop.sh dev watch` |
| Send keyboard and pointer input | `sh desktop.sh dev control` |

Pass arguments individually. Use `-- sh -c '...'` for shell syntax. File paths are relative to the guest home or absolute. Write stages stdin locally and replaces the destination after checking the byte count. Existing regular files retain permission bits. A symlink is replaced. A failed producer can still send a short but complete stdin stream.

Install tmux in the image for a reconnectable terminal. On a networked Debian guest run `ortam exec dev -- sudo apt-get update` then `ortam exec dev -- sudo apt-get install -y tmux`. Detach with Ctrl-B then D. Without tmux you get a temporary shell. Use `ortam exec dev --tty -- COMMAND` for a separate interactive process. Piped stdin stays a byte stream.

Preview prints one local URL on stdout. Keep the command running. It forwards up to 32 simultaneous TCP connections to the guest’s loopback port. The URL signals a ready listener. The app must already be serving. Reopen after restarting the computer. Ctrl-C disconnects clients and leaves the app running.

Use a trusted workstation and trusted guests. Other local clients can reach loopback ports. A preview gives access to everything served on that port. Use a separate browser profile without sensitive cookies. Never expose the listener publicly.

## First run

**0.16 requires a fresh store and working directory.** Finish old sessions with the matching release and export any files you need first. Never mix versions in one store.

Use trusted images, runners and workloads in one trust domain. The guest has sudo. Allow several GiB of free space.

On Ubuntu 24.04 x86-64, enable access to `/dev/kvm` and `/dev/fuse`. Software emulation can take minutes.

```sh
sudo apt install qemu-system-x86 qemu-utils libnbd-bin fuse3 genisoimage openssh-client curl libdigest-sha-perl util-linux libcurl4-openssl-dev pkg-config
```

On Apple Silicon, install QEMU 11.1 or later with Homebrew. Build with stable Rust using `cargo install --locked --path .`. [Releases](https://github.com/mertozgun/nano-ortam/releases) also include binaries and scripts. The Mac binary has an ad hoc signature and lacks notarization.

```sh
sh image.sh
ortam import base debian.qcow2
ortam up dev
ortam exec dev -- uname -a
```

By default, import creates a private `~/.nano-ortam` directory with a random `key` and encrypted `store`. Back up the key separately. Losing it makes the store unreadable. A local disk does not survive losing the host. Set `ORTAM_HOME` to change the working directory. To use an external store, set both `ORTAM_STORE` and `ORTAM_KEY_FILE`. Keep different CPU architectures in separate stores. Matching blocks share an object. Reusing the key reveals block equality across stores.

## Prepare a project once

The base image includes Python, but no Git or compiler. Use a temporary machine for repeatable setup. It makes no durable changes until you explicitly save. If the runner dies during setup, start again.

```sh
ortam up prep --internet --ephemeral
ortam exec prep -- sudo apt-get update
ortam exec prep -- sudo apt-get install -y --no-install-recommends git gcc libc6-dev make
ortam exec prep -- git clone --depth 1 --branch v1.3.1 https://github.com/madler/zlib
ortam stop prep tools
ortam up project --from tools
ortam exec project -- sh -ec 'cd zlib && ./configure --static && make -j2 && make test'
```

`project` is persistent and offline. Branch it for competing attempts. Each attempt starts with the compiled tree and running processes. Discard one and keep the other's files.

```sh
ortam fork project --ephemeral left right
ortam exec right -- sh -ec 'cd zlib && make test'
ortam stop left
ortam stop right winner
ortam up review --from winner
```

## Which work survives?

| Command | What it does |
| --- | --- |
| `up dev` | Check a running computer, resume a suspension or boot the latest disk. New names start from `base`. |
| `up prep --ephemeral` | Use a fresh name. Plain stop discards everything. Use `stop prep SAVE` to keep files. No suspend or fork. |
| `exec dev -- COMMAND` | Work in the live VM. Even a failed command can leave useful edits. |
| `save dev draft` | Save files and keep running. Open a copy with `up review --from draft`. |
| `stop dev [SAVE]` | Shut down and commit files. Processes end. |
| `suspend dev` | Pause work and release the VM. The name now holds files, memory and device state. |
| `inspect dev` | Read JSON with the durable state, configuration and revision. A claim alone cannot prove liveness. |
| `delete a b` | Shut down and remove each named computer. Saves and local templates remain. Shared storage is not erased. |
| `run dev -- COMMAND` | Run on a stopped or new computer. Commit only on success. |
| `run --from draft -- COMMAND` | Test a copy. Throw away all writes. |

Use lowercase names with digits, dots, underscores or hyphens. Start with a letter, digit or underscore. Each `ls` row gives the type and name separated by a tab. Use `up NAME` for a computer and `up NEW --from NAME` for a save. Disk flushes and plain `stop` advance the computer without creating snapshot names. If another writer wins, look for the recovery name in the error. Both `up` and named `run` accept `--from SAVE` only for a new name.

**For repeated calls, use `exec dev -- COMMAND`.** Each command starts a new process. Bare `exec dev` joins the shared shell when tmux is installed. Timers, background work and connections continue while the VM runs. Ortam never infers that a quiet guest is safe to pause.

**For isolated jobs, use run.** Stop the computer first. Jobs inherit the computer’s settings. Use `run --offline dev -- COMMAND` or `run --internet --from draft -- COMMAND` for a one-off override. A running or suspended computer rejects named jobs. Standard input, output, error and status pass through. Reserve 125 for runner errors and 255 for SSH failures. Lost replies leave completion uncertain. Check results before replaying side effects.

```sh
git archive HEAD | ortam run ci -- sh -ec 'tar -xf - && python3 -m unittest discover'
```

Deletion proceeds one name at a time. After a lost reply check `inspect` and `ps` before retrying. Reusing a name starts fresh. A later delete by name affects the replacement.

Concurrent writers starting from the same disk compete for one next revision. Only one can win. A conflicting live save can still be recovered by its printed save name. Check `ls` before relying on it.

## Resource limits and recovery

- New computers start with 1,024 MiB, two CPUs and restricted networking. Set even `--memory` in MiB and `--cpus` on a new or stopped computer. Settings survive shutdown, suspend and disk recovery.
- Use `--internet` or `--offline` on boot, wake or fork. Forks inherit the parent policy by default. **Internet access can also reach private services and host metadata.** Use trusted workloads only. Reconnect external sessions after wake or fork.
- On Linux runners with reserved RAM, set `ORTAM_MEMFD=1` in the runner environment to keep writable RAM off the filesystem on boot and live forks. This requires access to the runner’s file descriptors through `/proc`. Budget for each guest, concurrent forks and disk caches below the memory pressure limit. Without swap, exceeding that limit can stall work for minutes or kill a VM. Leave it unset for file-backed RAM on constrained hosts.
- KVM jobs and internet boots report unused pages. A memory image keeps its virtual devices even if its network policy changes. Workers with page reporting need separate writable RAM.
- A persistent VM waits for the store on every dirty disk flush. Use a durable filesystem on independent storage for databases. **S3 is expensive for frequent commits.** A single SQLite transaction can require several round trips and several small objects. A local directory on a disposable disk dies with that disk.
- A successful `exec` can leave data buffered in Linux. Use application transactions with full synchronization or `fsync` files and their containing directories. `ortam write` syncs the destination filesystem. A failed command can leave durable edits. Stop applications for a consistent backup. Only `suspend` preserves processes.
- A failed disk flush can end the session. Check `$ORTAM_HOME/NAME.log` and the recovered data before retrying. An unconfirmed write may have reached storage. For `unsaved`, fix storage and follow the printed retry command.
- Each flush stores compressed changes in 4 KiB pages. More than 4,096 changed pages or a full chain of 128 records forces a synchronous checkpoint of dirty 2 MiB blocks. Sparse writes can make this slow. Directory stores reclaim superseded change records after publication. S3 retains them. Full revisions and unique blocks accumulate on both.
- After runner loss, rely only on confirmed commits. Disk reads fetch compressed 2 MiB blocks on demand. Keep storage reachable. A read failure can end a session. S3 reads can cache disk blocks locally. Monitor space and object counts. There is no general garbage collector. Preserve all revisions, blocks and claims. Protect runner storage with encryption. Working files, keys and RAM can be plaintext.
- Suspend needs scratch space for RAM and the working disk. Use even MiB sizes. Background work pauses and external connections can break. Reconnect clients after wake. Stop before resizing.

## Fork a computer

```sh
ortam fork dev left right
ortam fork left --offline experiment
ortam delete right experiment
```

A running parent pauses once. A suspended parent stays asleep. Both pass processes and unsaved files to independent children. A stopped parent gives each child a fresh boot from its disk. Forking after wake can read the entire memory image. Allow space for every copy and a temporary snapshot. Check `ps` after partial failure. Successful siblings keep running.

For throwaway attempts use `fork dev --ephemeral a b`. Or capture once with `template dev` and reuse with `fork dev --from-template a b` even after stopping dev. Temporary forks from a live parent or template can share frozen memory when page reporting is off. Temporary workers keep writes on the runner. Plain `stop a` or guest shutdown discards edits. Use `stop b winner` to keep a disk save.

Memory forks duplicate credentials, application randomness and process state. Linux may retain stale sockets. Linux reseeding requires Python 3 and happens after processes can run. Use fresh boots across identities. Protect `$ORTAM_HOME/dev.template` and any interrupted `.fork-*` copies. Keep templates unchanged during use and retire them before upgrades.

## Optional desktop

```sh
ortam up setup --internet --ephemeral
sh desktop.sh setup install
ortam stop setup desktop
ortam up work --from desktop
sh desktop.sh work start
sh desktop.sh work watch
sh desktop.sh work control
sh desktop.sh work screen > before.png
sh desktop.sh work type -- 'echo hello' > typed.png
sh desktop.sh work key Return > after.png
```

After a click, wait for the expected page state before acting again. The immediate screenshot may precede the update. Reopen previews after wake. Run watch and control in separate terminals. Open each printed link in a browser. The optional desktop shares tmux session `main` with `ortam exec work`. The agent can use xdotool actions and PNG screenshots on display `:99`. Browser viewers connect to the same display. Close the tab to leave. Run `ortam exec work -- sudo systemctl stop desktop` to end the display and invalidate both passwords. This can end a tmux server started by the desktop. Detach by closing the tab to keep working.

Keep the links private. Each contains a VNC password in the URL fragment. Watch blocks remote input at the display server. Control gives shell access and allows concurrent input. Agree on who types before taking over. The application owns that handoff. Browser history, the guest and anyone with CLI access must be trusted. Fork and suspend copy credentials in memory. These links are for one trusted group, unsuitable for tenant authorization.

## Run across servers

Give each runner a private local home and the same store and key. Generate a 64-digit hex key once with `openssl rand -hex 32` and keep its file private. Use a shared filesystem or a private S3 bucket with HTTPS, path-style access, ordered strongly consistent listing and conditional creates. Set scoped read, write and list credentials in `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`. Live VMs cannot refresh temporary credentials.

```sh
export ORTAM_KEY_FILE=/path/to/shared-key
export ORTAM_STORE=s3://YOUR-BUCKET/amd64
export AWS_ENDPOINT_URL_S3=https://nbg1.your-objectstorage.com
export AWS_REGION=nbg1
```

Import on one runner. Configure one trusted controller with verified SSH aliases, `ORTAM_POOL=a,b` and a private persistent absolute `ORTAM_HOME`. Initialize once with `mkdir -m 700 -p "$ORTAM_HOME" "$ORTAM_HOME/owners"`. Back up that directory. Configure noninteractive SSH environments. Leave pool and controller variables unset on runners. Set `ORTAM_CONTROLLER=controller` on clients.

Use a pool of compatible runners. The controller picks a runner on first start and after confirmed stop or suspend. Live forks follow the parent. Template forks stay on the runner that captured the template. If its creation reply is lost, halt placement changes and verify the template on that runner. Restore the controller’s `owners/.template-NAME` file with the exact runner alias and no newline before using it. Jobs can run anywhere. Use one controller and avoid direct starts on managed runners. A failed start can reserve a name. Each preview connection uses one SSH channel per hop. If concurrent browsers exceed the session limit on a shared SSH connection, use the OpenSSH default of separate connections for that alias.

### What happens if a runner fails?

The latest encrypted revision identifies the computer’s state and any disk changes needed to recover it. Each persistent `up` or `fork` claims the next revision before any guest instruction runs. Two runners racing to wake the same session cannot both win. Keep one strongly consistent store with conditional creation and the same key. Match Ortam, QEMU, OS, CPU and accelerator. Linux fetches RAM on demand and prefetches likely pages. macOS reads the entire image.

1. If suspend fails, check `ps` on the source. If the guest is running, fix storage and retry suspend. If the VM stopped, retry `up dev` there. Keep its home directory for the encrypted recovery record.
2. A lost reply can leave an outstanding claim. Check the original runner first. If `ps` shows `unconfirmed`, login and clock sync are still retrying. An unreachable runner may still be executing.
3. **Manual recovery only.** Shut down the previous runner and prevent restart before repointing its SSH alias. After fencing, `up dev --recover` boots the latest committed disk and abandons process state. This bypasses any newer local recovery record. Try ordinary `up` on the source first. Disk recovery skips RAM compatibility checks and still requires the same CPU architecture. Uncommitted edits can be lost. Check external effects before repeating work. Never roll back revision history. If the controller loses its directory, halt starts and reconcile ownership first.

## Verify

Run these checks as an unprivileged user. They exercise permission failures.

```sh
cargo test --locked --release
BIN=ortam sh fleet.sh
for suite in check live resume; do BIN=ortam sh "$suite.sh" debian.qcow2 || exit 1; done
```
