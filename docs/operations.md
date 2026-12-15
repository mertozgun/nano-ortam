# Recover a sandbox

A lost connection can leave the sandbox running. Before you retry a command or recover the disk, check which server can still write to it. A second copy could repeat a payment or a deployment.

In the example below, `dev` is the sandbox you lost contact with. If an agent is helping, ask it to report what it finds before it changes anything.

## Start with the evidence

```sh
ortam inspect dev
ortam ps
```

`inspect` reads storage. `ps` asks the runners. Check the exit status of both commands. If the first server failed, [drain the surviving runners and replace it](storage.md#replace-a-server) before recovering disks.

- **Stopped or suspended.** Try `ortam up dev`. If a resume fails, inspect again. A refusal before execution can preserve the suspension. A failed reply after execution begins can leave a claim.
- **Claimed.** One runner has permission to write. Check that runner's `$ORTAM_HOME/dev.log` and preserve its working directory. It can hold the only pending suspension or newer disk data.
- **No such computer.** Check the store and the original name and ID. A bare `up` can create a replacement.

## If the runner responds

| Status in `ps` | What to do |
| --- | --- |
| `starting` | Check the runner log. Avoid overlapping starts. |
| `running` | Check the application before replaying a command. |
| `unconfirmed` | Let the current operation finish. Check storage and local write access. Try `ortam exec dev -- true`. The runner retries guest login, clock, and DNS checks. |
| `stopping` | Check Linux with `exec` if reachable. Retry `ortam stop dev`. |
| `unsaved` | Restore storage access and retry `ortam stop dev` on the same runner. Preserve its working files. |

If startup status couldn't be published, the guest may still be active while the runner retries. Restore access to the runner directory. If writes to the live disk fail, execution can end. Check the last confirmed data before restarting work.

## If suspension or shutdown failed

- If `suspend` says `retry up on this runner`, storage may show `claimed` while `ps` shows nothing. Restore storage access. Run `ortam up dev` on the original runner with the same `ORTAM_HOME`. It can still have the pending suspension. Disk recovery would give up that memory.
- If `stop` says `saved as recovery-…`, inspect that name and the original. The separate disk can contain newer changes. Check both before choosing which to keep.

## If the runner is lost

Host loss doesn't release a running computer's claim on its disk.

![The old runner loses contact while holding a claim. Isolate it before using the same stored computer on a replacement runner. Only the confirmed disk survives.](figures/recovery.svg)

1. **Power off the old runner and prevent it from restarting.** Verify that it cannot execute or write. Losing SSH access or waiting for a timeout is insufficient. If you can't verify isolation, stop here.
2. Connect to the same independent store with the same key. Run `recover` on the disk's CPU architecture. In a pool the controller runs it. For a detached volume, mount the existing filesystem without formatting it. If the disk lived only on the lost host, you need a backup.
3. Run `ortam inspect dev` again. Verify the computer ID (shown below as `ID`) and copy the current `recovery` value. For an incompatible suspension, first try a [matching runner](deploy.md#match-the-runners).
4. **Only if you can give up memory and any newer pending state**, run `ortam server recover dev@ID TOKEN` with that value. The token protects against a changed claim or suspension. It cannot tell whether the old machine is dead.
5. Inspect again. Expect `stopped`. You can make a disk copy with `ortam save dev@ID review` before starting Linux. Run `ortam up dev@ID`, check application data, and reconcile external effects before sending new work.

## What survived a reset

In one [release test](https://github.com/mertozgun/nano-ortam/releases/download/v0.17.0/experiments.md), two SQLite writers used full synchronization. A physical server reset interrupted both. After manual recovery on another machine, every acknowledged row matched its recorded hash. One in-flight row per disk was absent.

| Store | Rows verified | Recovery |
| --- | ---: | ---: |
| Independent volume | 246 of 246 | 8.53 s |
| Hetzner S3 | 37 of 37 | 28.17 s |

Times run from the start of manual recovery through the last check. They exclude detection, isolating the old host, and attaching the volume. Including operator work, checks finished about 116 and 138 seconds after the reset acknowledgment. Neither process survived. One reset cannot predict the outcome of another interrupted transaction.
