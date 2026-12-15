# Run one server or a pool

Keep one server until you need more capacity. That server runs computers and accepts requests from your app. With a second server it also decides where to start each computer. Both servers use the same S3 store.

![One server handles the API and runs computers. A second server can run more computers over SSH. Both use the same store.](figures/layouts.svg)

## Work from your laptop

On your laptop, install the CLI for Apple silicon or x86-64 Linux. The [script](https://ortam.dev/install.sh) checks the latest release against its SHA-256 checksum. Run it again to update.

```sh
curl -fsSL https://ortam.dev/install.sh | sh
```

Look for the installed version. Run the printed `export PATH` command if you see one. In Bash scripts, use `set -eo pipefail` to stop on download errors.

For an older server, use the [release](https://github.com/mertozgun/nano-ortam/releases) that matches its `ortam --version` and verify the download against `SHA256SUMS`.

Set up a trusted SSH alias for the first server, here `box`.

```sh
export ORTAM_CONTROLLER=box
ortam ls
ortam exec dev -- whoami
```

You'll see `base`, `dev` and then `debian`. Keep that terminal for [previews](access.md#preview-an-app) or [desktop access](desktop.md). SSH must work without prompts.

## Before maintenance

Schedule downtime for a release or layout change. Pause clients, finish jobs and record the IDs of computers you care about with `ortam inspect NAME`. On the first server, stop the API and suspend or stop every computer.

```sh
sudo systemctl stop ortam-api
ortam suspend dev
ortam ps
```

Continue only if `ps` succeeds and prints nothing. Stop clients separately. Short-lived `run` jobs don't appear in `ps`. If a server is missing, [isolate it and recover its computers](operations.md#if-the-runner-is-lost) first.

## Add a second server

Use the same verified Linux binary on both servers. If you need another copy, match `ortam --version` on the first server to the [release](https://github.com/mertozgun/nano-ortam/releases) and verify its checksum. Give it its own S3 credentials for the same prefix. Provision a private copy of the first server's encryption key at `$HOME/store-key` using your normal secret manager. Both servers must be trusted with all computers.

On the **second server**, install it as a runner called `second`. It won't start another API.

```sh
ORTAM_RUNNER=second ORTAM_KEY_FILE="$HOME/store-key" \
  ./ortam-linux-x86_64 install s3://my-bucket/ortam
```

On the **first server**, configure and verify a noninteractive SSH alias named `second` for that account. The API needs the same SSH access without an interactive agent. Use the first server's original release file. Replace `ID` with the ID you recorded for `dev`.

```sh
ssh -o BatchMode=yes second hostname
ORTAM_POOL=.,second ./ortam-linux-x86_64 install s3://my-bucket/ortam
ortam up dev@ID
ortam inspect dev@ID --live
```

The dot means the first server also runs computers. Check the original ID and `live: running`. Your app keeps its endpoint and token. The first server remains a single point of failure for requests. Placement samples configured memory. It doesn't reserve capacity.

## Upgrade or change the pool

After [pausing work](#before-maintenance), run the [install command](install.md#install-on-the-server) from the new release on each runner, then on the first server. Use the same prefix. Ortam remembers each host's role and settings. If a step fails, keep clients paused, correct the problem and repeat. Check `ortam ps` and start a computer before reopening access.

To change membership, set `ORTAM_POOL` on the first server to the full comma-separated list starting with `.`. To return to one server, prefix its install command with `ORTAM_POOL=`. Retire removed hosts and revoke their storage credentials separately.

## Move a manual installation

For a computer already in S3, pause work and stop all computers on the old installation. Record their IDs and back up the encryption key. Disable the old API and prevent the old hosts from starting work again. On a fresh server, [download the new release](install.md#download-the-release). Set the original S3 variables and `ORTAM_KEY_FILE` to your backup path. Run the new installer against the original prefix with a stopped `base`. Check the IDs and files before switching clients. A local directory needs a separate [store copy](storage.md#reclaim-space).

## Match the runners

Suspended computers need compatible CPU features, QEMU, acceleration and host OS. Match the CPU architecture across the store. Before an incompatible upgrade, use `ortam stop` to keep files and end processes. [Disk recovery](operations.md) gives up suspended execution.
