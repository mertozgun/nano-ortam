# Set up storage

By default, the sandbox's disk lives on the server that runs it. To keep the disk if you lose the server, choose a separate volume or S3 before you import Debian. Suspended sandboxes also store their memory and device state.

If your agent handles setup, give it the path or bucket name. Configure keys on the server and keep them out of the chat.

| Location | Choose it when |
| --- | --- |
| Local disk (default) | You want fast writes and can restore from a backup or start over. |
| Independent volume | You can reattach the filesystem to another host and want lower write latency than S3. |
| S3 | Several runners need the same data and the workload tolerates remote flushes. |

Changing the location selects another store. It doesn't move your computers. [Compare durable write times](performance.md#the-cost-of-a-flush) before choosing.

## Create a shared key

Skip this for the default local store. For a **new** volume or S3 prefix, generate one key on a trusted host. Keep a separate backup. A new key can't read an existing store.

```sh
mkdir -m 700 "$HOME/ortam-keys"
export ORTAM_KEY_FILE="$HOME/ortam-keys/store"
(umask 077 && set -C && openssl rand -hex 32 > "$ORTAM_KEY_FILE")
```

Make the same key available privately to each runner and controller. Reusing the key across stores reveals which blocks are identical. Each host needs its own `ORTAM_HOME` for working files.

## Use a volume

Mount the volume first. Choose a directory on it and set both storage variables before [import](install.md#import-debian-once).

```sh
export ORTAM_STORE=/mnt/data/ortam
export ORTAM_KEY_FILE="$HOME/ortam-keys/store"
```

Use a filesystem with durable sync and atomic hard links. For a pool, every participant needs a consistent view of that directory. A single-attach volume can move between hosts after you isolate the previous writer.

## Use S3

Choose a private bucket with path-style HTTPS access, strongly consistent ordered listing, and conditional creation. Use a fresh prefix. Supply scoped list, read, and write permissions through `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`. Live sessions can't refresh credentials and reject `AWS_SESSION_TOKEN`.

Set your own bucket, prefix, endpoint, and signing region. This example uses Hetzner's FSN1 region.

```sh
export ORTAM_STORE=s3://YOUR-BUCKET/amd64
export ORTAM_KEY_FILE="$HOME/ortam-keys/store"
export AWS_ENDPOINT_URL_S3=https://fsn1.your-objectstorage.com
export AWS_REGION=fsn1
```

[Import once](install.md#import-debian-once), then run `ortam ls` on each participant. Expect `base`. Keep the environment available in new shells. Avoid bucket expiration rules. Old objects can still contain the only copy of a shared block.

## What reaches storage

![Two disks share unchanged blocks. After an edit and a clean stop, the copy points to one new block. Packing copies only the blocks that the remaining computers still use.](figures/storage.svg)

Disk and memory share encrypted 2 MiB blocks. A fork can point to the same unchanged blocks. Disk flushes can publish compressed changes as small as a 4 KiB page. The running guest waits for confirmation. A storage outage can stop it.

A successful command can leave bytes in Linux buffers. For data that must survive a crash, sync files and their containing directories, or use the database's durable commit mode. A disk flush can't preserve a running process or reverse an external action.

## Reclaim space

Before using [request keys](commands.md#give-each-user-a-computer), upgrade every controller and runner to v0.20 or later. Older binaries cannot read copies made with a request key. Use one store throughout a request.

Deleting a computer retires its ID. Superseded records and blocks can accumulate. `pack` makes a fresh store containing retained computers and their referenced data.

1. Stop or suspend **every** computer. Finish all `run` jobs. Prevent clients, controllers, and runners from writing until the switch is complete. A claim blocks packing, but an empty `ps` alone doesn't prove the store is quiet.
2. On a host with direct access, unset `ORTAM_POOL` and `ORTAM_CONTROLLER`. Run `ortam pack /mnt/data/packed`. The parent must exist. Choose a new path outside the source and allow space for a second copy.
3. Keep the same key. Verify the retained names and test a restore in an isolated copy. For S3, upload the entire packed directory to a fresh prefix.
4. Point every participant at the new store before allowing writes. Retire the old store separately. Never let both copies accept writes.

In the [retention trial](performance.md#check-the-numbers), packing reduced 79.4 GB to 1.40 GB. Adding 64 stopped copies cost 5.98 MB in metadata and zero new content blocks. Four cycles of use, deletion, and packing returned to the starting size.
