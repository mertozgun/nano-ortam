# nano Ortam

Run a Linux computer, save its disk, and start independent copies on any compatible runner.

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

Remote commands use your SSH config. Verify that `ssh a ortam saves` and `ssh b ortam saves` see the same checkpoints from a noninteractive shell. Configure storage on the runners. The client sends command arguments over SSH.

```sh
ortam --host a up dev --memory 2048 --cpus 2
ortam --host a save dev project
ortam --pool a,b up review --from project
ortam --pool a,b ps
ortam --host b exec review -- pwd
```

Use the printed runner for subsequent commands. Names belong to a runner. A pool chooses the reachable runner with the least guest RAM assigned among those where the name is free. It doesn't check physical capacity or coordinate concurrent placements. If SSH drops, check `ps` and `saves` before retrying. After losing A, run `ortam --host b up replacement --from project`.

## Suspend and resume a process

Start with `--resumable` to keep a process across a shutdown of QEMU. Use the same host, QEMU version, store, key and private `ORTAM_HOME` throughout.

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

If the host is lost or resume fails after consumption, use `ortam up work --from lunch` for disk recovery. This starts a new boot. To prevent replay, never copy or restore old memory directories. If you need only a disk fork, use `save` instead.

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
- `saves` lists immutable names. Each encrypted disk map references compressed 2 MiB blocks. The runner fetches missing blocks on demand and preloads blocks used during the previous boot. Only completed saves survive runner loss. Use `suspend` on a surviving runner to retain processes.
- `ps` shows name, MiB, CPUs, last checkpoint and state. Automatic saves run every 300 seconds by default. Set `ORTAM_AUTOSAVE_SECS=0` before starting to disable them. Check `$ORTAM_HOME/NAME.log` for failures. If the state is `unsaved`, fix storage and retry `ortam stop NAME NEW_NAME`.
- A terminal disk error or VM crash loses unsaved work. Restart from the last confirmed name. The local working disk and cache are plaintext under `ORTAM_HOME` (default `~/.nano-ortam`, mode 700). Protect runner storage. Cache and store usage grow over time. You can clear the local cache when all sessions are stopped. Never expire individual store blocks. Multiple saves can share them.

The [v0.1 command](https://github.com/mertozgun/nano-ortam/tree/v0.1.0) still works with a separate local directory of unencrypted qcow2 files. To bring one forward, import the image with its parent files in place.

## Verify

```sh
cargo test --locked --release
BIN=ortam sh live.sh debian.qcow2
BIN=ortam sh resume.sh debian.qcow2
BIN=ortam sh check.sh debian.qcow2
```
