# Keep your computers in S3

## Use S3

Give Ortam a private bucket with path-style HTTPS access, strongly consistent ordered listing and conditional creation. Give each host list, read and write access to the chosen prefix. Disable object expiry. Old objects can still contain the only copy of a shared block.

For a new install, provide these four environment variables in the server account. The examples use Hetzner's FSN1 region.

| Variable | Value |
| --- | --- |
| `AWS_ENDPOINT_URL_S3` | `https://fsn1.your-objectstorage.com` |
| `AWS_REGION` | `fsn1` |
| `AWS_ACCESS_KEY_ID` | The host's access key ID |
| `AWS_SECRET_ACCESS_KEY` | The matching secret |

Use your secret manager. Live sessions can't refresh credentials and reject temporary session tokens. The [installer](install.md) saves the settings in a private file. To rotate credentials, pause work and rerun the installer with all four variables. Verify new access before retiring the old credentials.

## Replace a server

Pause clients and [isolate the lost server](operations.md#if-the-runner-is-lost). Keep surviving servers on the same release. Restore the original S3 settings and key from backup.

**If a secondary failed**, repeat the [runner installation](deploy.md#add-a-second-server) with its original alias and release. Update the first server's SSH alias and verify the replacement's host key. Skip the first-server install below.

**If the first server failed in a pool**, sign in to each surviving runner. Use its original alias in place of `second`. Suspend or stop each computer listed there before installing the replacement.

```sh
export ORTAM_RUNNER=second
ortam ps
ortam suspend dev
ortam ps
```

**To replace the first or only server**, wait for empty runner lists and finish all jobs. On the replacement, restore the SSH aliases. Use the same release and prefix. For a pool, export `ORTAM_POOL` with the original list, such as `.,second`. Leave it unset for a single server.

```sh
ORTAM_KEY_FILE="$HOME/store-key" ./ortam-linux-x86_64 server install s3://my-bucket/ortam
```

**After either replacement**, check IDs with `ortam inspect NAME`. Resume suspended computers with `ortam up NAME@ID`. Only [recover claims](operations.md#if-the-runner-is-lost) held by the isolated server. A new first server gets a new API token. Update clients before resuming traffic.

Changing the storage location selects a different store. It doesn't copy any data. The installer refuses to switch an existing account to another prefix.

## Filesystem storage

The underlying binary also works with a directory on local disk or a mounted volume. Use a filesystem with durable sync and atomic hard links. A local disk can be [faster for databases](performance.md#the-cost-of-a-flush). Losing that disk loses the only copy unless you've backed it up. The managed installation uses S3.

## What reaches storage

![Two disks share unchanged blocks. After an edit and a clean stop, the copy points to one new block. Packing copies only the blocks that the remaining computers still use.](figures/storage.svg)

Disk and memory share encrypted 2 MiB blocks. A fork can point to the same unchanged blocks. Disk flushes can publish compressed changes as small as a 4 KiB page. The running guest waits for confirmation. A storage outage can stop it.

A successful command can leave bytes in Linux buffers. For data that must survive a crash, sync files and their containing directories, or use the database's durable commit mode. A disk flush can't preserve a running process or reverse an external action.

## Reclaim space

Deleting a computer retires its ID. Superseded records and blocks can accumulate. `pack` makes a fresh store containing retained computers and their referenced data.

1. Stop or suspend **every** computer. Finish all `run` jobs. Prevent clients, controllers, and runners from writing until the switch is complete. A claim blocks packing, but an empty `ps` alone doesn't prove the store is quiet.
2. On an isolated maintenance host, use the downloaded binary with the original [store and key](commands.md#configuration) and no pool or controller. Run `./ortam-linux-x86_64 server pack /mnt/data/packed`. The parent must exist. Choose a new path outside the source and allow space for a second copy.
3. Keep the same key. Verify the retained names and test a restore in an isolated copy. For S3, upload the entire packed directory to a fresh prefix.
4. Install on fresh hosts with the packed prefix and original key before allowing writes. Retire the old store separately. Never let both copies accept writes.

In the [retention trial](performance.md#check-the-numbers), packing reduced 79.4 GB to 1.40 GB. Adding 64 stopped copies cost 5.98 MB in metadata and zero new content blocks. Four cycles of use, deletion, and packing returned to the starting size.
