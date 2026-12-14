# Choose what survives

Want a build to finish after you close your laptop? [Start it in the background](access.md#leave-a-job-running) and leave the sandbox running. Suspending pauses the build. Stopping keeps the files, but you’ll need to restart the build.

```sh
ortam up dev
ortam exec dev -- python3 --version
ortam ps
```

Here, `dev` is the name of the sandbox. The first `ortam up dev` creates it. From then on, the same command finds it running, resumes it, or boots it from disk. Its files and settings stay with it, even [across servers](deploy.md).

## Step away

![Stop keeps the disk. Suspend also keeps memory. Save creates a stopped copy. Fork starts another computer.](figures/lifecycle.svg)

| What you need | What to do |
| --- | --- |
| A background job, timer, or server keeps running | Disconnect. Leave the computer running. |
| Continue a process later | `ortam suspend dev` releases the CPU and RAM. Use `ortam up dev` to resume. |
| Keep files across a shutdown | `ortam stop dev` shuts down Linux. The next `up` starts a fresh boot. |

Ortam never suspends a quiet computer automatically. While suspended, programs do no work. Clocks can jump on wake, and external connections may need to reconnect. A suspended computer needs [compatible hardware and software](deploy.md#match-the-runners) to resume.

## Make another computer

A fork copies the whole sandbox, including installed packages and uncommitted edits. Pick a fresh name for each copy. You can fork a copy again.

- `ortam save dev clean` makes a stopped copy of the disk. Start it later with `ortam up clean`. Pause application writes first if several files must agree.
- `ortam fork dev one two` starts both children now. A running computer pauses once while Ortam copies it. A suspended one stays asleep. If you fork a stopped computer, each copy boots from disk. [Try it with a web server](fork.md).

If you plan to make more copies later, suspend the original once it’s ready. Ortam can reuse the saved memory each time you fork it. Each running copy still needs its own RAM. [See the timings](performance.md#time-to-useful-work).

A fork with memory also copies secrets, random generator state, and sockets. Programs can run before Linux reseeds its randomness. Disk copies can share a Linux machine ID and credentials too. For a separate identity, run `ortam up` with a new name and an untouched `base`.

## Keep the winner

Continue under the winning name. To bring back one file, use [read and write](access.md#transfer-files). There is no automatic merge.

`ortam delete one two` ends any live sessions and retires both names. A replacement gets a new ID. Shared data stays available to other computers. [Pack the store](storage.md#reclaim-space) to reclaim old data.
