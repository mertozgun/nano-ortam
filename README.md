# nano Ortam

Give an agent a Linux computer with a permanent name. Join it, leave it running or put it away.

```sh
ortam up dev
ortam exec dev
# Exit the shell or detach from tmux.
ortam suspend dev
ortam up dev
```

The second `up` continues the same Linux session, even on a different compatible runner. Reconnect with `ortam exec dev`. Use `stop dev` when you only need files. Use `ps` to see live computers.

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

Use trusted images, runners and workloads in one trust domain. The guest has sudo. Allow several GiB of free space. **v0.13 changes the storage format.** Start with a new store, key and runner directory.

On Ubuntu 24.04 x86-64, enable access to `/dev/kvm` and `/dev/fuse`. Software emulation can take minutes.

```sh
sudo apt install qemu-system-x86 qemu-utils libnbd-bin fuse3 genisoimage openssh-client curl libdigest-sha-perl util-linux libcurl4-openssl-dev pkg-config
```

On Apple Silicon, install QEMU 11.1 or later with Homebrew. Build with stable Rust using `cargo install --locked --path .`. [Releases](https://github.com/mertozgun/nano-ortam/releases) also include binaries and scripts. The Mac binary has an ad hoc signature and lacks notarization.

```sh
export ORTAM_HOME="$HOME/.ortam13"
export ORTAM_STORE="$ORTAM_HOME/store"
export ORTAM_KEY_FILE="$ORTAM_HOME/key"
mkdir -m 700 "$ORTAM_HOME"
(umask 077 && set -C && openssl rand -hex 32 > "$ORTAM_KEY_FILE")
sh image.sh
ortam import base debian.qcow2
```

Keep the exports. Back up the key separately. Matching compressed blocks share an encrypted object. Reusing the key reveals block equality across stores. Losing it makes the store unreadable. Import the verified Debian 13 image once per store. Use separate stores for different CPU architectures.

## Which work survives?

| Command | What it does |
| --- | --- |
| `up dev` | Resume a suspension or boot the latest disk. New names start from `base`. |
| `exec dev -- COMMAND` | Work in the live VM. Even a failed command can leave useful edits. |
| `save dev draft` | Save files and keep running. Open a copy with `up review --from draft`. |
| `stop dev [SAVE]` | Shut down and commit files. Processes end. |
| `suspend dev` | Pause work and release the VM. The name now holds files, memory and device state. |
| `run dev -- COMMAND` | Run on a stopped or new computer. Commit only on success. |
| `run --from draft -- COMMAND` | Test a copy. Throw away all writes. |

Use lowercase names with digits, dots, underscores or hyphens. Start with a letter, digit or underscore. Use `saves` to list named snapshots. Disk flushes and plain `stop` advance the computer without creating snapshot names. If another writer wins, look for the recovery name in the error. Both `up` and named `run` accept `--from SAVE` only for a new name.

**For repeated calls, use `exec dev -- COMMAND`.** Each command starts a new process. Bare `exec dev` joins the shared shell when tmux is installed. Timers, background work and connections continue while the VM runs. Ortam never infers that a quiet guest is safe to pause.

**For isolated jobs, use run.** Stop the computer first. A running or suspended computer rejects named jobs. Standard input, output, error and status pass through. Reserve 125 for runner errors and 255 for SSH failures. Lost replies leave completion uncertain. Check results before replaying side effects.

```sh
git archive HEAD | ortam run ci -- sh -ec 'tar -xf - && python3 -m unittest discover'
```

Concurrent writers starting from the same disk compete for one next revision. Only one can win. A conflicting live save can still be recovered by its printed save name. Check `saves` before relying on it.

## Resource limits and recovery

- `up` defaults to `--memory 1024 --cpus 2` and restricted networking. `--internet` also exposes host-reachable services, potentially including metadata. Enable it only for trusted work.
- On KVM, isolated jobs and internet-enabled guests report unused pages to the host. Offline live computers retain fork support. Private memory copies must keep their pages intact.
- A persistent VM waits for the store on every dirty disk flush. Use a durable filesystem on independent storage for databases. **S3 is expensive for frequent commits.** A single SQLite transaction can require several round trips and several small objects. A local directory on a disposable disk dies with that disk.
- A successful `exec` can leave data buffered in Linux. Use application transactions with full synchronization or `fsync` files and their containing directories. `ortam write` syncs the destination filesystem. A failed command can leave durable edits. Stop applications for a consistent backup. Only `suspend` preserves processes.
- A failed disk flush can end the session. Check `$ORTAM_HOME/NAME.log` and the recovered data before retrying. An unconfirmed write may have reached storage. For `unsaved`, fix storage and follow the printed retry command.
- Each flush stores compressed changes in 4 KiB pages. More than 4,096 changed pages or a full chain of 128 records forces a synchronous checkpoint of dirty 2 MiB blocks. Sparse writes can make this slow. Directory stores reclaim superseded change records after publication. S3 retains them. Full revisions and unique blocks accumulate on both.
- After runner loss, rely only on confirmed commits. Disk reads fetch compressed 2 MiB blocks on demand. Keep storage reachable. A read failure can end a session. S3 reads can cache disk blocks locally. Monitor space and object counts. There is no general garbage collector. Preserve all revisions, blocks and claims. Protect runner storage with encryption. Working files, keys and RAM can be plaintext.
- Suspend needs scratch space for RAM and the working disk. Use even MiB sizes. Background work pauses and external connections can break. Reconnect clients after wake. To change resources or networking, stop and boot again.

## Branch a running computer

```sh
ortam fork dev left right
ortam exec left -- sh -c 'echo left > note'
ortam exec right -- cat note
```

The parent pauses once. Each child inherits the open processes and unsaved files. Writes stay independent. Use a running parent without internet. Forking after wake can read the entire memory image. Allow space for every copy and a temporary snapshot. Check `ps` after partial failure. Successful siblings keep running.

For throwaway attempts use `fork dev --ephemeral a b`. Or capture once with `template dev` and reuse with `fork dev --from-template a b` even after stopping dev. Both paths share frozen memory. Temporary workers keep writes on the runner. Plain `stop a` or guest shutdown discards edits. Use `stop b winner` to keep a disk save.

Forks inherit credentials, application randomness, identities and connections. Linux reseeding requires Python 3 and happens after processes can run. Use fresh boots across identities. Protect `$ORTAM_HOME/dev.template` and any interrupted `.fork-*` copies. Keep templates unchanged during use and retire them before upgrades.

## Optional desktop

```sh
ortam up setup --internet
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

Run watch and control in separate terminals. Open each printed link in a browser. The optional desktop shares tmux session `main` with `ortam exec work`. The agent can use xdotool actions and PNG screenshots on display `:99`. Browser viewers connect to the same display. Close the tab to leave. Run `ortam exec work -- sudo systemctl stop desktop` to end the display and invalidate both passwords. This can end a tmux server started by the desktop. Detach by closing the tab to keep working.

Keep the links private. Each contains a VNC password in the URL fragment. Watch blocks remote input at the display server. Control gives shell access and allows concurrent input. Agree on who types before taking over. The application owns that handoff. Browser history, the guest and anyone with CLI access must be trusted. Fork and suspend copy credentials in memory. These links are for one trusted group, unsuitable for tenant authorization.

## Run across servers

Give each runner a private local home and the same store and key. Use a shared filesystem or a private S3 bucket with HTTPS, path-style access, ordered strongly consistent listing and conditional creates. Set scoped read, write and list credentials in `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`. Live VMs cannot refresh temporary credentials.

```sh
export ORTAM_STORE=s3://YOUR-BUCKET/amd64
export AWS_ENDPOINT_URL_S3=https://nbg1.your-objectstorage.com
export AWS_REGION=nbg1
```

Import on one runner. Configure one trusted controller with verified SSH aliases, `ORTAM_POOL=a,b` and a private persistent absolute `ORTAM_HOME`. Initialize once with `mkdir -m 700 -p "$ORTAM_HOME" "$ORTAM_HOME/owners"`. Back up that directory. Configure noninteractive SSH environments. Leave pool and controller variables unset on runners. Set `ORTAM_CONTROLLER=controller` on clients.

Use a pool of compatible runners. The controller picks a runner on first start and after confirmed stop or suspend. Live forks follow the parent. Template forks stay on the runner that captured the template. If its creation reply is lost, halt placement changes and verify the template on that runner. Restore the controller’s `owners/.template-NAME` file with the exact runner alias and no newline before using it. Jobs can run anywhere. Use one controller and avoid direct starts on managed runners. A failed start can reserve a name. Each preview connection uses one SSH channel per hop. If concurrent browsers exceed the session limit on a shared SSH connection, use the OpenSSH default of separate connections for that alias.

### What happens if a runner fails?

A single encrypted revision holds the disk and the computer’s state. Each persistent `up` or `fork` claims the next revision before any guest instruction runs. Two runners racing to wake the same session cannot both win. Keep one strongly consistent store with conditional creation and the same key. Match Ortam, QEMU, OS, CPU and accelerator. Linux fetches RAM on demand and prefetches likely pages. macOS reads the entire image.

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
