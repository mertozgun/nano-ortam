# Choose what survives

Tell your agent what should keep running when you leave. If a build needs to finish over lunch, leave `dev` running. If you suspend it, the build waits for you.

```sh
ortam up dev
ortam exec dev -- python3 --version
ortam ps
```

Each computer keeps its own disk and settings. `up` creates `dev` the first time. Later calls find the running computer, wake it, or boot its disk. The same command works [across servers](deploy.md).

## Step away

![Stop keeps the disk. Suspend also keeps memory. Save creates a stopped copy. Fork starts another computer.](figures/lifecycle.svg)

| What you need | What to do |
| --- | --- |
| A build, timer, or server keeps running | Disconnect. Leave the computer running. |
| Continue a process later | `ortam suspend dev` releases the CPU and RAM. Use `ortam up dev` to resume. |
| Keep files across a shutdown | `ortam stop dev` shuts down Linux. The next `up` starts a fresh boot. |

Ortam never suspends a quiet computer automatically. While suspended, programs do no work. Clocks can jump on wake, and external connections may need to reconnect. A suspended computer needs [compatible hardware and software](deploy.md#match-the-runners) to resume.

## Make another computer

If all you need is a second checkout, [Git worktrees](https://git-scm.com/docs/git-worktree) take less setup. For an independent copy of the whole computer, pick a fresh name. You can fork a copy again.

- `ortam save dev clean` makes a stopped copy of the disk. Start it later with `ortam up clean`. Pause application writes first if several files must agree.
- `ortam fork dev one two` starts both children now. A running computer pauses once while Ortam copies it. A suspended one stays asleep. If you fork a stopped computer, each copy boots from disk. [Try it with a web server](fork.md).

For repeated forks, suspend a prepared computer once. You pay for the memory capture once. Each running child still loads its own RAM. [See the timings](performance.md#time-to-useful-work).

A fork with memory also copies secrets, random generator state, and sockets. Programs can run before Linux reseeds its randomness. Use a fresh boot when identities must differ. Remove credentials from the disk too.

## Keep the winner

Continue under the winning name. To bring back one file, use [read and write](access.md#transfer-files). There is no automatic merge.

`ortam delete one two` ends any live sessions and retires both names. A replacement gets a new ID. Shared data stays available to other computers. [Pack the store](storage.md#reclaim-space) to reclaim old data.
