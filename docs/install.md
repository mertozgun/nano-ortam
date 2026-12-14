# Install Ortam on Linux

Give your agent SSH and sudo access to a fresh bare-metal server with x86-64, Ubuntu 24.04, KVM and internet access.

> Install Ortam with local storage. Stop if you find an existing installation or store. Start `dev`, show me `ortam exec dev -- whoami` and leave it running.

If you need to survive losing the server, choose [a volume or S3](storage.md) before you start.

## Check the server

Use one shell in an empty directory as a regular user with sudo. Stop if `command -v ortam` prints a path, `~/.nano-ortam` exists or [Ortam settings](commands.md#configuration) point to another store or controller.

Upgrading from 0.16 or earlier? Export files with the old version first. Version 0.17 needs a fresh store and working directory.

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

The first import creates an encrypted store and a key under `~/.nano-ortam` by default.

```sh
sh image.sh
ortam import base debian.qcow2
ortam ls
```

The script downloads Debian 13 and verifies its checksum. Expect `base` in the list. Leave it stopped. Each new name starts with a copy of that disk.

Back up the key separately. The default is `~/.nano-ortam/key`. Losing it makes the store unreadable.

## Start a sandbox

The first boot can stay silent for tens of seconds. Run `ortam ps` in another shell to check for `starting`.

```sh
ortam up dev
ortam exec dev -- whoami
```

Expect `debian`. Run `ortam exec dev` to join your agent, [fork a web server](fork.md) or [connect from your laptop](deploy.md#work-from-your-laptop).

If `up` reports a missing file on first use, check that `ortam ls` shows `base` in the same shell. Check the [storage settings](commands.md#configuration) before importing again.
