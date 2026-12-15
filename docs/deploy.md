# Run one server or a pool

Keep one server until you need more capacity. That server runs computers and accepts requests from your app. With a second server it also decides where to start each computer. Both servers use the same S3 store.

![One server handles the API and runs computers. A second server can run more computers over SSH. Both use the same store.](figures/layouts.svg)

## Work from your laptop

On your laptop, install the CLI for Apple silicon or x86-64 Linux. It uses SSH and needs no KVM access or storage credentials. The [script](https://ortam.dev/install.sh) checks the latest release against its SHA-256 checksum. Run it again to update.

```sh
curl -fsSL https://ortam.dev/install.sh | sh
```

Look for the installed version. Run the printed `export PATH` command if you see one. In Bash scripts, use `set -eo pipefail` to stop on download errors.

Set up a trusted SSH alias for the server account. Here we use `box`. Check that `ssh -o BatchMode=yes box hostname` works without a prompt.

```sh
ortam connect box
ortam ls
ortam exec dev -- whoami
```

After the [first computer](install.md#run-your-first-command), expect `base`, `dev` and then `debian`. Open a new terminal and try `ortam exec dev`. Ortam remembers the SSH alias across shells.

Run `ortam connect` to see the alias. To switch, run `ortam connect other`. If Ortam can't inspect `base` there, it keeps the previous alias. `ortam disconnect` forgets the alias. Running computers and open previews keep working.

SSH gives you the server account's access. Reserve it for trusted developers. For an application, use the [private API](api.md).

## Before maintenance

Schedule downtime for a release or layout change. Pause clients, finish jobs and record the IDs of computers you care about with `ortam inspect NAME`. On the first server, stop the API and suspend or stop every computer.

```sh
sudo systemctl stop ortam-api
ortam suspend dev
ortam ps
```

Continue only if `ps` succeeds and prints nothing. Stop clients separately. Short-lived `run` jobs don't appear in `ps`. If a server is missing, [isolate it and recover its computers](operations.md#if-the-runner-is-lost) first.

## Add a second server

Use the same verified `ortamd-linux-x86_64` binary on both servers. If you need another copy, match `ortam --version` on the first server to the [release](https://github.com/mertozgun/nano-ortam/releases) and verify its checksum. Give it its own S3 credentials for the same prefix. Provision a private copy of the first server's encryption key at `$HOME/store-key` using your normal secret manager. Both servers must be trusted with all computers.

On the **second server**, install it as a runner called `second`. It won't start another API.

```sh
ORTAM_RUNNER=second ORTAM_KEY_FILE="$HOME/store-key" \
  ./ortamd-linux-x86_64 install s3://my-bucket/ortam
```

On the **first server**, configure and verify a noninteractive SSH alias named `second` for that account. The API needs the same SSH access without an interactive agent. Use a separate copy of the same Linux binary on the first server. Replace `ID` with the ID you recorded for `dev`.

```sh
ssh -o BatchMode=yes second hostname
ORTAM_POOL=.,second ./ortamd-linux-x86_64 install s3://my-bucket/ortam
ortam up dev@ID
ortam inspect dev@ID --live
```

The dot means the first server also runs computers. Check the original ID and `live: running`. Your app keeps its endpoint and token. The first server remains a single point of failure for requests. Placement samples configured memory. It doesn't reserve capacity.

## Upgrade or change the pool

[Pause work](#before-maintenance). On each runner and then the first server, download the new release in an empty directory. Use the same version across the pool.

```sh
asset=ortamd-linux-x86_64
url=https://github.com/mertozgun/nano-ortam/releases/latest/download
curl -qfsSLO "$url/{$asset,SHA256SUMS}" &&
  grep -E "^[a-f0-9]{64}  $asset$" SHA256SUMS | sha256sum -c - &&
  chmod 700 "$asset"
```

Check for `OK` before you continue. Run the new binary directly. This upgrades a standard v0.24 installation in place. Keep the old binary until you verify the upgrade.

```sh
./ortamd-linux-x86_64 install s3://my-bucket/ortam
```

Use the original prefix. Ortam remembers the role and storage settings. If a step fails, keep clients paused, correct the problem and repeat. On the first server, check `ortamd status` and start a computer before reopening access.

To change membership, set `ORTAM_POOL` on the first server to the full comma-separated list starting with `.`. To return to one server, prefix its install command with `ORTAM_POOL=`. Retire removed hosts and revoke their storage credentials separately.

## Move a manual installation

For a computer already in S3, pause work and stop all computers on the old installation. Record their IDs and back up the encryption key. Disable the old API and prevent the old hosts from starting work again. On a fresh server, set the original S3 variables and `ORTAM_KEY_FILE` to your backup path. Run the [server installer](install.md#install-on-the-server) against the original prefix with a stopped `base`. Check the IDs and files before switching clients. A local directory needs a separate [store copy](storage.md#reclaim-space).

## Match the runners

Suspended computers need compatible CPU features, QEMU, acceleration and host OS. Match the CPU architecture across the store. Before an incompatible upgrade, use `ortam stop` to keep files and end processes. [Disk recovery](operations.md) gives up suspended execution.
