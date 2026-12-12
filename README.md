# nano Ortam

Give two people or agents the same Linux computer. Keep both results.

```sh
ortam debian.qcow2 project -- sh -c 'echo hello > note'
ortam project alice -- sh -c 'echo Alice >> note'
ortam project bob -- sh -c 'echo Bob >> note'
ortam alice review
```

In the shell, run `cat note`. You'll see `hello` and `Alice`. Type `exit` to save as `review`. The original project and Bob's copy stay unchanged.

## Install

On **Ubuntu 24.04 x86-64**, install the runtime tools. If `/dev/kvm` exists, your account needs read and write access, usually through the `kvm` group. Without the device, Ortam uses slower software emulation.

```sh
sudo apt install qemu-system-x86 qemu-utils genisoimage openssh-client curl libdigest-sha-perl util-linux
```

On **Apple Silicon**, install QEMU with `brew install qemu`. Use QEMU 11.1 or later. Build from source with stable Rust. The optional Apple Silicon binary has an ad hoc signature and no Apple notarization, so macOS may block it.

To build on either platform, clone the repo and run `cargo install --locked --path .` with stable Rust. Keep the checkout open for the next step.

For a **Linux binary install**, download `image.sh` and `ortam-linux-x86_64` from [Releases](https://github.com/mertozgun/nano-ortam/releases). From the download directory, run

```sh
mkdir -p "$HOME/.local/bin"
install -m 755 ortam-linux-x86_64 "$HOME/.local/bin/ortam"
export PATH="$HOME/.local/bin:$PATH"
```

## Create the store

From the directory containing `image.sh`, run

```sh
export ORTAM_STORE="$HOME/.local/share/ortam"
mkdir -p -m 700 "$ORTAM_STORE"
script="$PWD/image.sh"
(cd "$ORTAM_STORE" && sh "$script")
```

The script verifies the Debian 13 cloud image against a pinned SHA-512 checksum. The examples above now work from any directory in this terminal.

## Bring a project

```sh
git archive HEAD | ortam debian.qcow2 source -- tar xf -
ortam source tests -- python3 -m unittest discover
ortam tests inspect
```

Standard input, output and error go through SSH. Run a whole task per boot. Normal exits from 0 to 254 save the disk and return the command's status. SSH cannot distinguish exit 255, a signal and a lost connection. These leave the disk unpublished. Ortam errors return 1, so check the `Saved` message even if the command fails.

If publication fails after shutdown, Ortam prints a private temporary directory. Before it expires, keep the parent mounted at the same path and copy the result to a fresh destination with `qemu-img convert -f qcow2 -O qcow2 /path/to/temporary/disk rescued.qcow2`. Set `umask 077` first. Interrupted runs can leave incomplete disks.

## Separate storage from compute

`ortam BASE NEW [-- COMMAND ...]` takes two names in one directory. Set `ORTAM_STORE` on each runner. It defaults to the current directory.

- **One laptop** — use a local directory.
- **Replace a server** — put the directory on an independent volume. Unmount it after shutdown and attach it to the next server. The mount path can change.
- **Several runners** — mount the same trusted filesystem on each. It must support hard links, file and directory sync and consistent reads. Use the same filesystem user ID on all runners. Disks are owner-readable only. Give every output a new name. Concurrent saves to one name can have only one winner.

The VM reads unchanged blocks from the store on demand. It writes changes to local temporary space. After shutdown, Ortam copies only the new layer into the store, records its parent by name and publishes it without overwriting an existing file. A lost runner loses unfinished work. Only a store outside the runner protects completed saves against runner loss.

Keep parents unchanged and in place. Copy the whole directory between compatible machines of the same CPU architecture. To export a single result without its parents, use a fresh destination.

```sh
umask 077
qemu-img convert -f qcow2 -O qcow2 "$ORTAM_STORE/alice" standalone.qcow2
```

Use trusted disks, runners and workloads. Disks are unencrypted. Anyone who can read the store can read their contents. Guests have sudo, 2 virtual CPUs, 1 GiB RAM, a 3 GiB disk including Debian, and no outbound internet. Bring dependencies with your project. Files survive, processes end. Interrupting the CLI can leave private scratch files in the system temporary directory. There is no automatic backup.

## Check

Run this from the checkout or download `check.sh` from the same release.

```sh
BIN=ortam sh check.sh "$ORTAM_STORE/debian.qcow2"
```

The check boots real VMs, moves a three-layer store, boots a standalone export, and races two writers. Allow several GiB of temporary space.
