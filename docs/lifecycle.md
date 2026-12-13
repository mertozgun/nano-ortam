# Choose what survives

A name like `dev` points to a computer in storage. The computer keeps its own disk and settings. A server runs it while you work.

```sh
ortam up dev
ortam exec dev -- python3 --version
ortam ps
```

`up` creates `dev` the first time. Later calls find the running computer, wake it, or boot its disk. The same command works [across servers](deploy.md).

## Step away

![Stop keeps the disk. Suspend also keeps memory. Save creates a stopped copy. Fork starts another computer.](figures/lifecycle.svg)

| What you need | What to do |
| --- | --- |
| A build, timer, or server keeps running | Disconnect. Leave the computer running. |
| Continue a process later | `ortam suspend dev` releases the CPU and RAM. Use `ortam up dev` to resume. |
| Keep files across a shutdown | `ortam stop dev` shuts down Linux. The next `up` starts a fresh boot. |

Ortam never suspends a quiet computer automatically. While suspended, programs do no work. Clocks can jump on wake, and external connections may need to reconnect. A suspended computer needs [compatible hardware and software](deploy.md#match-the-runners) to resume.

## Make another computer

Use a fresh name for each copy. All copies can change independently and can fork again. The original keeps its state.

- `ortam save dev clean` makes a stopped copy of the disk. Start it later with `ortam up clean`. Pause application writes first if several files must agree.
- `ortam fork dev one two` starts both children now. A live parent pauses once. A suspended parent stays asleep. A stopped parent gives each child a fresh boot.

For repeated forks, suspend a prepared computer once. You pay for the memory capture once. Each running child still loads its own RAM. [See the timings](performance.md#time-to-useful-work).

A fork with memory also copies secrets, random generator state, and sockets. Programs can run before Linux reseeds its randomness. Use a fresh boot when identities must differ. Remove credentials from the disk too.

## Keep the winner

Continue under the winning name. To bring back one file, use [read and write](access.md#transfer-files). There is no automatic merge.

`ortam delete one two` ends any live sessions and retires both names. A replacement gets a new ID. Shared data stays available to other computers. [Pack the store](storage.md#reclaim-space) to reclaim old data.
