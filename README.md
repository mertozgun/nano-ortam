# nano Ortam

Run a command in a Linux VM. Get a new disk with the result.

```sh
cargo build --locked
target/debug/ortam .local/debian.qcow2 work.qcow2 -- sh -c 'echo hello > ~/note'
target/debug/ortam work.qcow2 review.qcow2 -- cat note
```

Leave off `-- COMMAND` for a shell. Type `exit` to save. Give two runs the same input and different outputs to try two ideas independently.

## What happens

1. QEMU creates an empty disk that reads unchanged blocks from the input.
2. A fresh VM boots from that disk. SSH runs your command or shell as `debian`.
3. After shutdown, Ortam publishes the new file without overwriting an existing one. It returns the command's exit code. SSH uses 255 for transport errors, so 255 leaves the disk unpublished.

Keep every parent at its original path and unchanged. Moving a parent breaks its descendants. To make a standalone disk, use a **new destination** in a private directory.

```sh
umask 077
qemu-img convert -f qcow2 -O qcow2 review.qcow2 standalone.qcow2
```

Only files survive. Processes end at shutdown. Disks are local and unencrypted. Use trusted images and workloads only. Each VM has two virtual CPUs, 1 GiB RAM and restricted networking. There is no cloud service or automatic backup.

## Reproduce

Tested on Apple Silicon with Rust, QEMU 11.1.1, OpenSSH and macOS hdiutil. The Linux path requires KVM and genisoimage and is untested. Use a matching [Debian 13 genericcloud image](https://cloud.debian.org/images/cloud/trixie/latest/) with cloud-init and the default debian account. This workspace already has the arm64 image under `.local/`.

```sh
sh check.sh .local/debian.qcow2
```

The check boots three VMs. It verifies files in home and /opt, a different boot ID, exit 42, an unchanged parent, and a standalone copy booted with its parent hidden. It also rejects invalid input and an existing destination.
