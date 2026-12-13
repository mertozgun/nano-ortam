# Install Ortam on Linux

Start with one bare-metal x86-64 server running Ubuntu 24.04. It runs your sandboxes with hardware virtualization (KVM). You can [connect from your laptop](deploy.md#work-from-your-laptop) once the first sandbox boots.

Use a regular account with sudo for package installation. Start in an empty directory. The server needs internet access. Your first sandbox can stay offline.

**Upgrading from 0.16 or earlier?** Export files with the old version first. Version 0.17 needs a fresh store and working directory.

## Check the server

```sh
sudo apt update
sudo apt install \
  qemu-system-x86 qemu-utils \
  genisoimage openssh-client curl \
  libdigest-sha-perl util-linux
```

QEMU runs the guest. Check that the account running Ortam can use KVM.

```sh
test -c /dev/kvm &&
  test -r /dev/kvm &&
  test -w /dev/kvm &&
  echo 'KVM ready'
```

Look for `KVM ready` before continuing. If `/dev/kvm` is missing, check virtualization in the server firmware and the KVM kernel modules. If the device belongs to the `kvm` group and you need access, run `sudo usermod -aG kvm "$USER"` and sign in again.

## Download the release

Download [v0.17.0](https://github.com/mertozgun/nano-ortam/releases/tag/v0.17.0) and check the files.

```sh
asset=ortam-linux-x86_64
url=https://github.com/mertozgun/nano-ortam/releases/download/v0.17.0
curl -fsSLO "$url/{$asset,image.sh,desktop.sh,SHA256SUMS}"
shasum -a 256 -c SHA256SUMS --ignore-missing
```

Continue only if the binary, `image.sh` and `desktop.sh` each print `OK`.

```sh
mkdir -p "$HOME/.local/bin"
install -m 755 "$asset" "$HOME/.local/bin/ortam"
export PATH="$HOME/.local/bin:$PATH"
ortam --version
```

Expect `ortam 0.17.0`. Keep `~/.local/bin` on your `PATH` in new shells. Save `desktop.sh` if you want a [graphical desktop](desktop.md).

## Import Debian once

By default, the first import creates an encrypted store and a key under `~/.nano-ortam`. To keep the disk on [an independent volume or S3](storage.md), configure storage **before** this step.

```sh
sh image.sh
ortam import base debian.qcow2
ortam ls
```

The script downloads Debian 13 and verifies its checksum. Expect `base` in the list. Leave it stopped. Each new name starts with a copy of that disk.

Back up the key separately. The default is `~/.nano-ortam/key`. Losing it makes the store unreadable.

## Start a computer

The first boot can stay silent for tens of seconds. Run `ortam ps` in another shell to check for `starting`.

```sh
ortam up dev
ortam exec dev -- whoami
```

When you see `debian`, Linux is ready. [Fork a running web server](../README.md#fork-a-running-web-server) on this same `dev`. Repeating `up dev` leaves it running.

If `up` reports a missing file on first use, check that `ortam ls` shows `base` in the same shell. Check the [storage settings](commands.md#configuration) before importing again.
