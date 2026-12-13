# nano Ortam

Give an agent a Linux computer it can leave and return to. [Set up a host](#set-up-one-host) once.

```sh
ortam up dev --internet
ortam exec dev -- sh -c 'echo first > note'
ortam suspend dev
ortam up dev
ortam read dev note
```

The last command prints `first`. Suspension also keeps running processes. Use `stop` instead when you only need files. Leave the computer running to keep timers, servers and connections active. Ortam never infers that a quiet computer is safe to suspend.

Use Ortam only with trusted users, guests and operators. The guest has sudo. Internet access can reach private services and host metadata. Keep unrelated customers on separate infrastructure.

## Set up one host

**0.17 requires a fresh store and working directory.** Finish old sessions with their original release and export files you need first.

On Ubuntu 24.04 x86-64, give your user access to `/dev/kvm`. Software emulation can take minutes.

```sh
sudo apt install qemu-system-x86 qemu-utils genisoimage openssh-client curl libdigest-sha-perl util-linux
```

On Apple Silicon, install QEMU 11.1 or later with Homebrew. The Mac release has an ad hoc signature and lacks notarization.

Download your host binary, `image.sh`, and optionally `desktop.sh` from [Releases](https://github.com/mertozgun/nano-ortam/releases). Verify `SHA256SUMS`, make the binary executable, and put it on your PATH as `ortam`. To build from source, install the libcurl development headers and pkg-config, then use stable Rust and `cargo install --locked --path .`.

```sh
sh image.sh
ortam import base debian.qcow2
ortam up dev --internet
ortam exec dev -- uname -a
```

The guest is Debian 13 with Python. Keep `base` stopped. Each new name starts with a copy of its disk. The first import creates a private `~/.nano-ortam` directory with a random `key` and an encrypted `store`. Back up the key separately. Losing it makes the store unreadable. To survive host loss, [use independent storage](#run-across-servers).

## Fork a working project

```sh
ortam exec dev -- sudo apt-get update
ortam exec dev -- sudo apt-get install -y --no-install-recommends git gcc libc6-dev make tmux
ortam exec dev -- git clone --depth 1 --branch v1.3.1 https://github.com/madler/zlib
ortam exec dev -- sh -ec 'cd zlib && ./configure --static && make -j2 && make test'
ortam suspend dev
ortam fork dev --offline a b
ortam fork a --internet a1 a2
ortam exec a1 -- sh -ec 'cd zlib && make test'
ortam delete b a2
ortam ls
```

Leave `dev` suspended to fork it again without waking it. Each child has its own files, processes, and network policy. Keep working on `a1` under its own name. To copy just the files, run `ortam save a1 review` then `ortam up review`.

On Debian, check `systemctl list-timers` before making many copies. If `apt-listchanges.timer` is enabled, run `ortam exec dev -- sudo systemctl start apt-listchanges.service` before suspension. This finishes Debian's one-time package scan once for the whole group.

## Join a running computer

Run `ortam up dev` to return to the original. It resumes the same computer, even if a different server starts it.

| Task | Command |
| --- | --- |
| Join the shared shell with tmux installed | `ortam exec dev` |
| Start a separate interactive process | `ortam exec dev --tty -- bash` |
| Run a command and get its exit status | `ortam exec dev -- python3 --version` |
| Copy files | `ortam write dev report < report` or `ortam read dev report > copy` |
| Open a new connection to an app | `ortam preview dev 8000` |
| Watch the existing display | `sh desktop.sh dev watch` |
| Send keyboard and pointer input | `sh desktop.sh dev control` |

With tmux installed, press Ctrl-B then D to detach. Rejoin with `ortam exec dev`. Without tmux you get a temporary shell. An ordinary command can end when the connection drops. For a job you can leave and check later, keep its log and exit status in the guest.

```sh
ortam exec dev -- tmux new-session -d -s build 'make -C zlib test > build.log 2>&1; echo $? > build.status'
ortam read dev build.log
ortam read dev build.status
```

The status file appears when the job finishes. Use a fresh filename for each job. Join a longer build while it runs with `ortam exec dev --tty -- tmux attach -t build`.

Pass arguments individually. Use `-- sh -c '...'` for shell syntax. Piped stdin stays a byte stream.

Paths start at the guest home unless absolute. `write` stages stdin locally, checks the byte count, replaces the destination, and syncs its filesystem. Existing regular files retain permission bits. A symlink gets replaced. A failed producer can still send a short but complete stdin stream.

Preview prints one local URL. Keep the command running. Up to 32 simultaneous TCP connections reach the guest's loopback port. The URL confirms the listener is ready. Start the app separately. Existing connections can break on suspension. The same listener accepts new connections after wake. Reopen after a cold boot.

Other local clients can reach loopback ports. Use a separate browser profile without sensitive cookies. Never expose the listener publicly.

## Choose what survives

| Command | Result |
| --- | --- |
| `up dev` | Leave a running computer alone, resume a suspension, boot the latest disk, or create a missing name. |
| `suspend dev` | Release compute and keep files, memory, and device state. |
| `stop dev` | Shut down Linux and keep files. Processes end. |
| `save dev draft` | Make a stopped copy of the disk. Keep the source in its current state. |
| `fork dev a b` | Start independent copies. A live parent pauses once. A suspended parent stays asleep. A stopped parent gives each child a fresh boot. |
| `delete a b` | End each live session and retire its name. Shared blocks stay in storage until you pack it. |

Use lowercase letters, digits, dots, underscores, and hyphens. Start with a letter, digit, or underscore. New names default to 1,024 MiB, two CPUs, and restricted networking. Set even `--memory` in MiB (512 to 65,536) and `--cpus` (1 to 64) on a new or stopped computer. Settings survive shutdown. Set `--internet` or `--offline` on boot, wake, or fork. Forks inherit the parent's policy by default.

Use `exec` for repeated work. Failed commands can leave useful edits.

For a job that should commit files only on success, start with a stopped computer.

```sh
ortam save dev trial
ortam run trial -- sh -ec 'cd zlib && make test'
ortam run trial --discard -- sh -ec 'cd zlib && make clean'
```

Each job boots separately. `--discard` leaves the disk unchanged. Add `--internet` or `--offline` before `--` to override networking for one job. Jobs do not appear in `ps`. Two jobs can both execute before one loses its commit. Deletion prevents a late commit but cannot cancel a job. Exit 125 can indicate an Ortam error and 255 an SSH failure.

## Handle interruptions

Use `ls` for names and `ps` for live sessions. Check the exit code before trusting either list. Use `inspect dev` for JSON with the computer ID, settings, revision, and storage state. A claim reserves one writer. It cannot prove the writer is alive.

1. After an interrupted fork, inspect each child. Successful siblings keep running. Use `up` on a published stopped or suspended child. A refused wake can leave the suspension intact. If execution might have begun, the claim remains and recovery can lose memory.
2. Before retrying an operation, pin its target with `NAME@ID`, as in `ortam delete "dev@$id"` with the ID from the original inspection. A repeated delete accepts an absent name and rejects a replacement. A plain name refers to whoever holds it now.
3. Check results before replaying a command. A lost reply can hide a completed operation. External effects can outlive a rollback or deletion.

## Add a desktop

```sh
ortam up work --internet
sh desktop.sh work install
sh desktop.sh work start
sh desktop.sh work watch
```

Open the printed link. In a separate terminal, run `sh desktop.sh work control` for input access. Both viewers see the same display. Close the tab to disconnect. The agent can run `sh desktop.sh work screen > screen.png` or `sh desktop.sh work key Return > after.png`. A screenshot can precede the update. The terminal shares tmux session `main` with `ortam exec work`.

Keep the links private. Each contains a VNC password. The display server blocks watch input. Control gives shell access and allows concurrent input. The application decides who types. Run `ortam exec work -- sudo systemctl stop desktop` to end the display and invalidate both passwords. This can end a tmux server started by the desktop.

## Run across servers

For one remote host, install Ortam there, set it up as above and set `ORTAM_CONTROLLER=host` on your client. Use a verified SSH alias. Try `ortam ls`. The client needs only Ortam and SSH. For frequent commands, [reuse SSH connections](https://man.openbsd.org/ssh_config#ControlMaster) with a private control socket per destination.

### Use a pool

Give each runner a private `ORTAM_HOME`. Put the same store and key in the noninteractive SSH environment of every runner and controller. Create the shared key once with `(umask 077 && openssl rand -hex 32 > key)` in a new private directory. Import on one runner. Keep CPU architectures in separate stores.

Use an independent filesystem with durable sync and atomic hard links, or a private S3 bucket with HTTPS, path-style access, ordered strongly consistent listing, and conditional creates. For S3, set scoped read, write, and list credentials in `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`. Live computers cannot refresh temporary credentials.

```sh
export ORTAM_KEY_FILE=/path/to/shared-key
export ORTAM_STORE=s3://YOUR-BUCKET/amd64
export AWS_ENDPOINT_URL_S3=https://fsn1.your-objectstorage.com
export AWS_REGION=fsn1
```

Set `ORTAM_POOL=a,b` on each controller and `ORTAM_CONTROLLER=controller` on clients. Leave both unset on runners. Keep runner aliases stable. A replacement controller reads ownership from storage. Use the same Ortam release everywhere.

Placement samples reachable runners and compares configured RAM. Reserve capacity separately. On Linux, guest RAM competes with other processes for memory. Leave headroom for bursts and use host limits appropriate for the workload. A wake or fork loads all saved RAM before execution. Disk blocks load on demand. Allow space for the working disk, the download cache on S3 runners, and temporary copies. Each preview connection uses an SSH channel per hop. Protect runner disks with encryption. Keys, RAM, and working files can be plaintext. Reusing an encryption key reveals block equality across stores.

### Recover from a failed runner

Live computers wait for storage on dirty disk flushes. Treat stored objects as immutable. Ortam can reuse a confirmed block without reading it again. A missing or damaged block can prevent recovery. A successful command can leave buffered data. Use full database synchronization or sync files and their containing directories. Stop writers for an application-consistent backup. S3 can take several round trips for one database transaction. A storage failure can end execution.

1. Check `ps` and `$ORTAM_HOME/NAME.log` on the source. Keep that directory for pending suspensions. Restore write access if startup status failed. The computer can remain active while the runner retries publication. For `unconfirmed`, let any current operation finish, then try `exec` to repair the guest. The runner retries missing login, clock and DNS checks. When systemd-resolved is active, a failed route update keeps the guest accessible and warns on `run`. For `stopping`, check Linux with `exec` if it is still reachable and retry `stop`. For `unsaved`, fix storage and retry `stop`.
2. An unreachable runner may still execute. **Power it off and prevent restart before taking over a claim.** For an incompatible suspension, try a matching OS, CPU, accelerator, and QEMU first.
3. To give up memory and keep the last confirmed disk, run `ortam inspect dev`, then `ortam recover dev TOKEN` using its `recovery` value. This also abandons any newer local recovery record. The token guards against a changed claim or suspension. It cannot prove a runner is dead.
4. Recovery leaves a stopped computer. You can now `save`, `delete`, or pack even a disk that cannot boot. Use `ortam up dev` for a fresh boot. If the reply was lost, inspect again before doing anything else.

Memory copies include credentials, application randomness, and sockets. Guest processes can run before Linux reseeding. Use fresh boots across identities. Reconnect external sessions after wake or fork.

### Reclaim storage

Disk and memory share encrypted 2 MiB blocks. Flushes store compressed 4 KiB changes. Full revisions and superseded objects accumulate. To reclaim them, stop or suspend all computers and prevent every client and runner from publishing during maintenance.

1. Run `ortam pack /new/empty-path` on a host with direct store access and no pool configured. The destination must not exist. Allow space for a second copy. Claims block packing.
2. Verify the retained computers and test recovery in isolation. Keep the same key. For S3, copy the complete packed directory to a fresh prefix.
3. Point every participant at the new store before allowing writes. Retire the old store separately. Never let both copies accept writes.

## Verify the build

Run the tests as an unprivileged user. They exercise permission failures.

```sh
cargo test --locked --release
for suite in check live resume fleet; do BIN=ortam sh "$suite.sh" debian.qcow2 || exit 1; done
```
