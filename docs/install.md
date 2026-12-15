# Install Ortam on Linux

We’ll create a sandbox called `dev` on a fresh x86-64 bare-metal server running Ubuntu 24.04 with KVM and internet access.

This guide uses local storage. If you need a copy that survives losing the server, choose [a volume or S3](storage.md) first.

If your agent has SSH and sudo access, send it this guide and the server name.

> Install Ortam with local storage. Stop if you find an existing setup. Create `dev`, show me the output of `ortam exec dev -- whoami` and leave the sandbox running.

## Check the server

Start in an empty directory as a regular user with sudo. Stay in the same shell. Stop if `command -v ortam` prints a path, `~/.nano-ortam` exists or [Ortam settings](commands.md#configuration) point to another store or controller.

Upgrading from 0.16 or earlier? Export your files with the old version first, then start with a fresh store and working directory.

```sh
sudo apt update
sudo apt install \
  qemu-system-x86 qemu-utils \
  genisoimage openssh-client curl \
  libdigest-sha-perl util-linux
```

Check that your account can use KVM to run virtual machines.

```sh
test -c /dev/kvm &&
  test -r /dev/kvm &&
  test -w /dev/kvm &&
  echo 'KVM ready'
```

Continue when you see `KVM ready`. If `/dev/kvm` is missing, check the firmware’s virtualization settings and the KVM kernel modules. If you need to join the device’s `kvm` group, run `sudo usermod -aG kvm "$USER"` and sign in again.

## Download the release

Download [the latest release](https://github.com/mertozgun/nano-ortam/releases/latest) and check the files.

```sh
asset=ortam-linux-x86_64
url=https://github.com/mertozgun/nano-ortam/releases/latest/download
curl -fsSLO "$url/{$asset,image.sh,desktop.sh,SHA256SUMS}"
shasum -a 256 -c SHA256SUMS --ignore-missing
```

Check for `OK` beside `ortam-linux-x86_64`, `image.sh` and `desktop.sh` before you continue.

```sh
mkdir -p "$HOME/.local/bin"
install -m 755 "$asset" "$HOME/.local/bin/ortam"
export PATH="$HOME/.local/bin:$PATH"
ortam --version
```

Check that the version matches the release you downloaded. Keep `~/.local/bin` on your `PATH` in new shells. Save `desktop.sh` if you want a [graphical desktop](desktop.md).

## Import Debian once

Prepare one Debian disk called `base`. When you run `ortam up` with a new name, Ortam copies that disk and gives the sandbox its own Linux machine ID and SSH keys.

```sh
sh image.sh
ortam import base debian.qcow2
ortam ls
```

The script verifies the Debian 13 download, boots it once with KVM and shuts it down after setup. The disk can grow to 64 GiB. Look for `base` in the list and leave it stopped.

Back up your encryption key off the server. It’s at `~/.nano-ortam/key` by default, or wherever `ORTAM_KEY_FILE` points. You’ll need it to restore your data.

## Start a sandbox

Create `dev` and run `whoami` inside it. You should see `debian`.

```sh
ortam up dev
ortam exec dev -- whoami
```

Open a shell with `ortam exec dev`. You can now [fork a running web server](fork.md) or [connect from your laptop](deploy.md#work-from-your-laptop).

To watch `dev` start, run `ortam ps` in another terminal on the server. Look for `starting`.

Missing file on first startup? Check `ortam ls` for `base` and verify your [storage settings](commands.md#configuration) before importing again.

## Replace a 0.17 base

Updating the binary alone keeps the old startup time. Existing sandboxes keep their disks when you replace `base`.

1. Upgrade the client, controller and every runner to the same current release. Pause new sandbox creation. Work on a runner with direct access to the store.
2. Run the new `sh image.sh` in an empty directory, then `ortam import prepared debian.qcow2`. Use unused names for `prepared` and `old-base`.
3. Check that `ortam inspect base` shows `stopped`. Run `ortam save base old-base` and verify the copy with `ortam inspect old-base`.
4. Replace `ID` with the ID of `base` from step 3. Run `ortam delete base@ID`, then `ortam save prepared base`. If the save fails and `base` is missing, run `ortam save old-base base`.
5. Start a fresh sandbox and run `whoami`. Once you’ve verified the new disk, you can [retire the extra copies](lifecycle.md#keep-the-winner).
