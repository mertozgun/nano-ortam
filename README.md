# nano Ortam

Run a Linux computer. Fork its disk for independent copies, or move a running process to another machine.

```sh
ortam up dev
ortam exec dev -- sh -c 'echo hello > note'
ortam save dev project
ortam up alice --from project
ortam exec alice -- cat note
```

Both computers stay running. Use `ortam ssh dev` for a shell. An agent can run commands while you work. Exiting the shell leaves the computer running. Use `ortam stop dev final` and `ortam stop alice` to shut them down and save.

## First run

Use trusted workloads, images and runners. The guest has sudo. Allow several GiB of free space.

**Ubuntu 24.04 x86-64** needs access to `/dev/kvm` for fast boots. Software emulation can take minutes.

```sh
sudo apt install qemu-system-x86 qemu-utils genisoimage openssh-client curl libdigest-sha-perl util-linux libcurl4-openssl-dev pkg-config
```

**Apple Silicon** needs QEMU 11.1 or later. Run `brew install qemu`. Prefer a source build on macOS because the release binary has an ad hoc signature and lacks notarization.

Build from this checkout with stable Rust using `cargo install --locked --path .`. Alternatively, download the matching binary and `image.sh` from [Releases](https://github.com/mertozgun/nano-ortam/releases). Install the binary as `ortam` in your PATH.

Choose a new private directory. Generate a key once and back it up separately. Losing this key makes the saves unreadable.

```sh
export ORTAM_STORE="$HOME/.nano-ortam/store"
export ORTAM_KEY_FILE="$HOME/.nano-ortam/key"
mkdir -p -m 700 "$HOME/.nano-ortam"
(umask 077 && set -C && openssl rand -hex 32 > "$ORTAM_KEY_FILE")
sh image.sh
ortam import base debian.qcow2
```

The script verifies a pinned Debian 13 image. Import it once per store and CPU architecture. Keep the two exports in your shell. Now run the example above.

## Run a disposable task

Give a trusted agent a fresh copy of a saved disk for one command. The VM exits with the command. Guest writes disappear, even on failure. The runner keeps its local block cache.

```sh
ortam run --from base -- python3 -c 'print(6 * 7)'
```

To test a committed Python project, stream the files into the guest from the host. Use a save with your dependencies already installed. This example needs only Python and tar in the guest.

```sh
set -o pipefail
git archive HEAD | ortam run --from base -- sh -ec '
  mkdir project
  cd project
  tar -xf -
  python3 -m unittest discover
'
```

Standard input, output, error and the exit code pass through. Send logs to stderr if the caller expects a patch or artifact on stdout. Check the exit status before using the output. Reserve 125 for runner failures such as a missing save and 255 for SSH failures. Commands returning either value are ambiguous. A lost connection leaves command completion uncertain.

Each call boots a fresh VM with restricted networking. Use `--boot DIR` before `--` to skip firmware with a matching kernel. For repeated tool calls, use `up` and `exec` instead. Disposable tasks have no session name, autosaves or entry in `ps`. Bound work inside the guest, for example with `ortam run --from base -- timeout 60 python3 tests.py`. A disconnected remote command may keep running until it exits. Killing the runner abruptly can leave temporary keys and logs under `ORTAM_HOME`.

## Keep a workspace between visits

Use one lowercase name for a person and their agent. Keep the computer running while they work.

```sh
ortam up dev --resumable
ortam exec dev -- sh -c 'echo draft > note'
ortam ssh dev
ortam save dev draft
ortam suspend dev lunch
ortam resume dev lunch
ortam stop dev
ortam up dev
ortam exec dev -- cat note
```

Commands share a running VM. A failing command can leave useful edits and logs. Neither success nor failure triggers a save. To keep a terminal session, install tmux in your guest, detach and reconnect with `ortam ssh dev -- tmux attach`. Suspend preserves processes and pauses their work. Stop saves files and ends processes.

`up dev` opens the latest committed disk, starting from `base` on first use. Saves, autosaves, suspension and shutdown advance that disk. Explicitly opening an older save leaves the current revision alone. Use a fresh name to branch. Uppercase and ephemeral sessions keep their original behavior.

For an isolated job that should publish only on success, use the same disk after stopping the live VM.

```sh
ortam run --env dev -- sh -ec 'echo reviewed >> note'
```

Use `--from SAVE` once to create a new job environment. Jobs boot from committed files. They cannot see unsaved changes. If two runners write from one revision, only one can advance it. A conflicting live save remains recoverable under its printed save name. Check application state after a lost reply before repeating work.

Keep every revision under `env-NAME/`. Revision numbers count down so the newest key sorts first. S3 must support ordered, strongly consistent listing and conditional creates. Failed commits can leave unused blocks. Keep different tenants on separately authorized stores, keys and runners.

## Storage and runners

| Layout | Setup |
| --- | --- |
| One machine | Use the directory above or an independent mounted volume. |
| One disposable runner | Set the S3 variables below before import. Keep the key outside the runner too. |
| Two or more runners | Install Ortam on each. Give them the same store and key. Use separate local caches. |

For S3, use a private bucket with path-style access, HTTPS, and conditional writes (`If-None-Match: *`). Set `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY` in the runner's environment. Use long-lived credentials scoped to this store with read, write and list permissions. Live sessions cannot refresh temporary credentials.

```sh
export ORTAM_STORE=s3://YOUR-BUCKET/amd64
export AWS_ENDPOINT_URL_S3=https://nbg1.your-objectstorage.com
export AWS_REGION=nbg1
```

### Use one name across runners

On one trusted controller, set `ORTAM_POOL=a,b` to a list of stable SSH aliases. Set both `ORTAM_POOL` and a private, persistent `ORTAM_HOME` in the controller’s noninteractive SSH environment. On first setup, run `mkdir -m 700 -p "$ORTAM_HOME" "$ORTAM_HOME/owners"` with an absolute home path. Never recreate a lost registry as an empty directory. Use lowercase environment names. Import images on an explicit runner with `ortam --host a import base debian.qcow2`. Verify SSH host keys and configure each runner to see the same encrypted store and key in a noninteractive shell. Leave `ORTAM_CONTROLLER` and `ORTAM_POOL` unset on runners.

Run these commands on the controller. From another trusted machine, set `ORTAM_CONTROLLER=controller` once to send the same commands through it.

```sh
ortam up dev --resumable
ortam exec dev -- pwd
ortam fork dev --ephemeral left right
ortam stop left
ortam stop right
ortam save dev project
ortam up review --from project
ortam ps
```

The controller samples two runners for a new name and prefers the lower assigned guest RAM. If neither responds, it tries another pair. This measures allocations, not free capacity. Live sessions stay pinned to their first runner across stops and lost replies. Isolated jobs choose a runner on each call. Fork children stay with their parent. A failed operation can reserve names. Existing commands go directly to the recorded owner. Only `ps` lists all runners.

Keep one controller directory per fleet. Back up `owners/` and start with empty runner namespaces. Mixing controllers or starting guests directly on a managed runner can create duplicate names. Unset `ORTAM_CONTROLLER` for direct administration. `--host` bypasses placement. `--pool a,b` selects a pool for one command. Use trusted operators with SSH access. This setup provides no tenant isolation.

For faster repeated commands, enable SSH connection reuse on trusted hosts using `ControlMaster auto`, `ControlPersist 60` and a private `ControlPath` such as `~/.ssh/ortam-%C`.

### Recover from runner loss

If SSH drops, the command may still be running. Ortam never retries on another runner. Before replacing a runner, shut down the old machine and prevent it from restarting. Repoint its SSH alias to a verified replacement with the same store and key. Recover the latest committed disk with `ortam up dev`. Use `--from project` for a specific checkpoint. Only completed checkpoints survive. Use `suspend dev lunch --portable` and a compatible replacement for live processes. A local suspend stays on its original server.

If the controller fails, stop new starts until you restore its directory and reconcile any missing names. An incomplete `ps` listing cannot prove a guest stopped.

## Choose what survives a wait

If an agent needs its live process after a wait, use `suspend` and `resume`. Suspension stops the VM and keeps a single-use checkpoint. Background work stops too. For short waits, leave the guest running.

For independent attempts, prepare a trusted project once. **Only use templates for trusted tasks from one user.** Each worker inherits processes, keys and application state. Capture a quiet guest without secrets or pending side effects.

Run this in Bash from a Git checkout. Only committed files travel to the guest. The standard image includes Python and tar. To add tools, install them in a trusted setup guest with `--internet`, save its disk with `ortam stop setup devtools`, then add `--from devtools` to the restricted boot below.

```bash
set -eo pipefail
ortam up tools --resumable
git archive HEAD | ortam exec tools -- sh -ec 'mkdir repo && cd repo && tar -xf -'
ortam template tools
ortam stop tools
ortam fork tools --from-template first second
```

Give each agent one shell tool. Bind the worker name in your application and pass the agent's script on stdin. Each call starts in the project directory. Files persist across calls. Shell variables and directory changes do not.

```python
import subprocess

def shell(script):
    return subprocess.run(
        ["ortam", "exec", "first", "--", "sh", "-ec", "cd repo && exec sh -es"],
        input=script, text=True, capture_output=True,
    )
```

Return stdout, stderr and the exit code to the agent. Use this example for small outputs. A lost connection leaves completion uncertain. Check the result before repeating any side effect.

Save the first worker’s disk, discard the second and continue from the saved disk.

```sh
ortam stop first result
ortam stop second
ortam up next --from result
```

The template runs no process. Workers share frozen RAM and disk changes. Reading a block leaves it shared. Editing it gives that worker a private 2 MiB block. Keep the template files unchanged while workers run. A template does not pause your server bill.

Keep the runner home on private encrypted storage. The local `$ORTAM_HOME/tools.template` directory contains plaintext RAM, disk changes and SSH keys. It survives shutdown and reuse of the name. Creation refuses to overwrite it. To retire it, stop all workers, prevent new forks and remove that exact template directory on the owning runner. Retire templates before changing CPU, QEMU or Ortam versions.

## Try three changes from the same running process

Use this for trusted, offline tests. Start a service, warm its caches, then give each attempt its own copy.

```sh
ortam up dev --resumable
ortam exec dev -- sh -c 'echo original > result'
ortam fork dev a b c
ortam exec a -- sh -c 'echo first > result'
ortam exec b -- cat result
ortam exec dev -- cat result
```

Both reads print `original`. The parent pauses once. Each child starts on the same host with a private copy of memory and unsaved disk changes. Fork creates no save. By default, children are ordinary sessions with autosave. Use `ortam stop a winner` to keep its disk, then stop the other sessions. Each stop saves a disk, even for discarded attempts. If any start fails, check `ortam ps` before retrying. Successful siblings keep running.

Use the same Ortam version, store and key. Budget RAM and local disk for each copy plus a temporary snapshot. Filling this disk can also cost the parent unsaved work. An interrupted fork can leave private plaintext copies in `$ORTAM_HOME/.fork-*`. Check for leftovers after all forks finish. Fork excludes `--internet` guests and guests running on portable RAM blocks. Copies share guest identities, SSH keys, open connections and potentially random generator state. Use a single trust domain, keep secrets out and reconnect clients. Use a fresh boot for independent identities or work that depends on fresh randomness.

Both regular and temporary forks require Python 3 and Linux kernel reseed support in the guest. The standard Debian image includes both. A new child must confirm login and reseeding before the startup deadline. If either fails, Ortam shuts down that child. Check `ortam ps` for successful siblings.

## Run temporary attempts

```sh
ortam up dev --resumable
ortam fork dev --ephemeral a b c
ortam exec a -- cat /run/ortam-id
ortam stop a
ortam stop b
ortam stop c winner
```

A plain `stop` immediately discards an ephemeral guest. Guest shutdown also discards it. No autosave runs. Save a result with `save NAME SAVE` or shut down cleanly with `stop NAME SAVE`. Existing saves remain. If the reply to a named stop is lost, check `ps` and `saves`. Retry an `unsaved` guest with `stop NAME SAVE`. Plain `stop` still discards it. Check `ortam ps` for the extra `ephemeral` column. Use the same CLI version on the runner and client.

The parent still pauses for one local snapshot. Temporary siblings map the same frozen RAM file. Each gets private changes as it writes. Budget space for the frozen image, dirty disk blocks and the memory each guest changes. Ephemeral guests cannot suspend or fork again. Use a regular fork for those operations.

Use `ortam up fresh --ephemeral --from base` for a new boot with a fresh seed and SSH keys. Use clean images that contain no private user data. Each new boot and fork gets a random label in `/run/ortam-id`. Resume keeps it. Treat the label as a convenience for logs. A fork asks Linux to reseed its kernel random generator with fresh host randomness before reporting ready. Processes can run before that step, and applications can retain copied random state, credentials and connections. Keep forks within one trust domain.

## Give each agent a desktop

Skip this for shell tasks. For trusted GUI tests, install the optional tools once in a clean Debian guest. The setup guest needs internet. Stop it and boot its saved disk with networking restricted.

```sh
ortam up setup --internet
sh desktop.sh setup install
ortam stop setup desktop

ortam up work --from desktop --resumable
sh desktop.sh work start
sh desktop.sh work screen > before.png
ortam fork work left right
sh desktop.sh left mousemove 200 140 click 1 type -- 'echo left' > typed.png
sh desktop.sh left key Return > left.png
sh desktop.sh right screen > right.png
```

Each child inherits the open terminal and gets independent focus, pointer and clipboard. The helper sends [xdotool](https://manpages.debian.org/trixie/xdotool/xdotool.1.en.html) arguments to the guest and returns a 1024 × 768 PNG on standard output. Use the exit status to decide whether to read it. For slow interfaces, take another screenshot after the app updates. A screenshot records what was visible at capture time.

Use `ortam exec left -- env DISPLAY=:99 …` for other GUI programs installed in the image. Keep the driver in trusted code. Anyone who controls this terminal can run commands in the VM. A fork copies the initial clipboard and application state, so start separate VMs for independent users. Stop all three guests when finished.

## Suspend and resume a process

Start with `--resumable`. For the fastest resume, keep the same host, QEMU version, store, key and private `ORTAM_HOME`.

```sh
ortam up work --resumable
ortam exec work -- sudo systemd-run --quiet --unit=timer sleep 3600
ortam exec work -- systemctl show timer.service -p MainPID
ortam suspend work lunch
ortam resume work lunch
ortam exec work -- systemctl show timer.service -p MainPID
ortam stop work
```

`suspend` pauses execution, saves the disk and releases the VM. The encrypted disk save works on any compatible runner. The private memory and device files stay on the original runner in `$ORTAM_HOME/lunch.sleep`. **RAM can contain secrets.** Use encrypted local storage. Allow space for two copies of guest RAM and the working disk. QEMU maps RAM from a file. Resume stages a private copy, which can take longer on filesystems without fast cloning.

`resume` consumes the memory snapshot once, just before guest execution. The guest keeps its processes and original network policy. Reconnect external clients and expect timers to need attention. Ortam sets the guest wall clock over SSH. Use regular boot for resumable guests. The direct kernel option below is for disk-only starts.

## Move a process to another runner

For portable suspend, choose an even number of MiB at startup. Use the same Ortam and QEMU versions, OS, CPU model and accelerator on both runners. The compatibility check can reject differences up front, but it cannot guarantee that every CPU feature or firmware setting matches. On Ubuntu, install `libnbd-bin fuse3` and allow the runner to mount with `/dev/fuse`.

```sh
ortam --host a up work --resumable
ortam --host a exec work -- sudo systemd-run --quiet --unit=timer sleep 3600
ortam --host a suspend work move1 --portable
ortam --host b resume work move1
ortam --host b exec work -- systemctl show timer.service -p MainPID
```

Wait for `Suspended move1 (portable)` before retiring A. The shared store holds encrypted RAM, guest SSH keys, device state and disk blocks. Only grant access to trusted runners. Linux preloads the 2 MiB RAM blocks used during the previous resume. Without that history, Linux preloads all stored RAM blocks if they total at most 384 MiB before compression. Larger snapshots start on demand. macOS downloads all saved RAM before starting. Keep storage reachable while the VM runs. A failed read can end the session. Heavy writes can slow down on the Linux memory mount. If login times out after resume, the command returns an error but leaves the VM running. `ps` shows `unconfirmed`. Ortam retries login and clock sync until the guest responds. If SSH never recovers, you can quit that VM's QEMU process on the host. This loses unsaved work.

After a move, use `suspend --portable` again or `stop` for disk only. Plain suspend refuses to upload memory. Linux reuses unchanged RAM blocks across moves. macOS uploads a full snapshot each time. The VM pauses during upload. Storage use can grow without bound. Keep all referenced objects and permanent `claims/` records. Never roll back the store or copy local memory snapshots. Either can replay a process.

If publication fails after shutdown, keep the source runner. Retry `resume` there with the same store and key. Ortam tries to keep an encrypted recovery record under `$ORTAM_HOME/pending`. Both paths require the same shared claim. The disk save remains. A crash or uncertain reply after claiming RAM can consume the only resume. For disk recovery, use `ortam up work --from move1`. This starts a new boot.

## Speed

Keep a session running for repeated commands. Defaults are 2 CPUs, 1 GiB RAM and the image's 3 GiB disk. Networking is restricted by default. Adding `--internet` also permits access to networks and services reachable from the host, potentially including metadata services. Use it only with trusted code.

To skip firmware and the bootloader, extract a matching kernel once from a trusted running guest on the same host.

```sh
mkdir -m 700 boot
kernel=$(ortam exec dev -- uname -r)
for f in vmlinuz initrd.img; do
  ortam exec dev -- sudo cat "/boot/$f-$kernel" > "boot/$f"
done
ortam up fast --from project --boot boot
```

This pins the kernel and assumes the Debian root partition is `/dev/vda1`. After a kernel upgrade, boot normally and repeat with a fresh directory. An incompatible kernel can fail to boot or load modules.

## What survives

- `save` syncs the guest, freezes a copy of changed blocks and uploads while the guest continues. Treat the result like a disk after power loss. Stop applications first for a consistent application backup. `stop` waits for shutdown before saving.
- `saves` lists immutable names. Each encrypted disk map references compressed 2 MiB blocks. The runner fetches missing blocks on demand and preloads blocks used during the previous boot. Only completed saves survive runner loss. Use `suspend NAME SAVE --portable` before retiring a runner to retain processes.
- `ps` shows name, MiB, CPUs, last checkpoint and state. Durable sessions save every 300 seconds by default. Set `ORTAM_AUTOSAVE_SECS=0` before starting to disable them. Check `$ORTAM_HOME/NAME.log` for failures. If the state is `unsaved`, fix storage and retry `ortam stop NAME NEW_NAME`.
- A terminal disk error or VM crash loses unsaved work. Restart from the last confirmed name. The local working disk and cache are plaintext under `ORTAM_HOME` (default `~/.nano-ortam`, mode 700). Protect runner storage. Cache and store usage grow over time. You can clear the local cache when all sessions are stopped. Never expire individual store blocks. Multiple saves can share them.

The [v0.1 command](https://github.com/mertozgun/nano-ortam/tree/v0.1.0) still works with a separate local directory of unencrypted qcow2 files. For a legacy disk named `fork`, use an explicit command such as `ortam fork NEW -- sh`. To bring one forward, import the image with its parent files in place.

## Verify

```sh
cargo test --locked --release
BIN=ortam sh live.sh debian.qcow2
BIN=ortam sh resume.sh debian.qcow2
BIN=ortam sh check.sh debian.qcow2
```
