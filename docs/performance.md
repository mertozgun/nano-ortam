# Size a host

Our Ryzen 7 7700 ran 96 sandboxes for an hour. They averaged **7.4 simultaneous tasks** because the clients waited between turns. Measure your own mix before choosing a limit, especially if many agents wake or compile together.

## First command in a fresh sandbox

On a Helsinki Ryzen 5 3600 with KVM and S3 storage in Nuremberg, a new sandbox took **12.63 s** to return `debian` for `whoami`, down from **20.32 s**. Version 0.18 prepares Debian once when you build `base`.

We timed `ortam up NAME` through `ortam exec NAME -- whoami` from the same laptop. These are medians of [three runs per version](https://github.com/mertozgun/nano-ortam/releases/download/v0.18.0/startup.csv), one at a time, with two virtual CPUs, 1 GiB RAM and guest internet disabled. The timer excludes building and importing `base`. One extra 768 MiB guest was idle during the 0.18 runs. After stopping it, we measured **11.18 s** across three more starts.

## Development workload

The remaining measurements come from [v0.17 development trials](https://github.com/mertozgun/nano-ortam/releases/download/v0.17.0/experiments.md). The host had 8 cores, 16 threads, about 62 GiB available to Linux, KVM, and encrypted local NVMe. Each guest had 2 virtual CPUs, 1,536 MiB, and internet access. The trials used several builds. The release includes later changes.

## Time to useful work

Four clients ran together. The table shows median wall time for the group on the host and in VMs on build `65730b2`. Eight durable batches and four native batches used a local Git bundle and a local Python package. Network downloads and model calls are outside the measurement.

| Task | Native | Ortam |
| --- | ---: | ---: |
| Start, clone, install, configure, build, and test | 1.68 s | 9.76 s |
| Edit, rebuild, and test while warm | 148 ms | 162 ms |
| 100 SQLite commits per client with full sync | 129 ms | 718 ms |

Use `exec` for a series of edits. For repeated forks, prepare and suspend once. All 16 children passed their first repository check in **2.24 s** from a suspended parent and **2.93 s** from a running one. These are medians of two batches each, excluding preparation. Live forks got slower than v0.16's 1.37 s because each child can now restore independently.

## One hour of work

Each turn edited zlib, rebuilt and tested it, verified the resulting code, then committed ten SQLite rows. Four guests also drove Chromium desktops and four ran headless browsers. The rest were coding workers. Each client waited five seconds after each response.

The table counts turns completed in one hour. The p95 is the time by which 95% of turns finished. RAM left is the lowest available memory on the host.

| VMs | Turns | p95 | RAM left |
| ---: | ---: | ---: | ---: |
| 72 | 48,309 | 542 ms | 27.4 GiB |
| 96 | 63,762 | 633 ms | 17.4 GiB |
| 112 | 73,392 | 841 ms | 11.1 GiB |

No turn failed in the three completed trials. Latencies include work that finished after the hour. The 112-computer run used a later build. At 120 computers, the test stopped after 40 minutes when available memory fell below the 8 GiB reserve. Wake checks at that load remain unverified.

At 96, the host averaged 7.73 busy cores during work and 0.64 while idle. Suspending the guests released their process memory. In two batches of 48 simultaneous wakes, 95% resumed within 6.40 s and 6.25 s. Allow headroom for bursts.

## The cost of a flush

A separate test timed 24 fully synchronized SQLite transactions from one client. Each row shows both runs in opposite test orders.

| Storage | First | Second |
| --- | ---: | ---: |
| Guest on local NVMe | 144 ms | 130 ms |
| Independent volume over an encrypted link | 1.28 s | 1.29 s |
| Hetzner S3 through a test relay | 2.53 s | 2.30 s |

Each S3 run used 59 requests including metadata. A remote disk can survive host loss, but each durable commit waits for storage. [See the reset test](operations.md#what-survived-a-reset).

## Estimate cost

At the trial price of €0.2655 per host-hour and full occupancy, 96 residents cost **€0.00277 each per hour** or **€0.00416 per 1,000 turns**. Model inference, storage, network traffic, operations, reserve capacity, and tax are extra. Suspending a computer frees capacity. You still pay for the host.

One storage model priced an additional suspended child at about **€0.00062 per month**. That assumes a shared parent, 97–99 MB per child after packing, a 64 KiB minimum per object, 730 hours, and €0.0087 per TB-hour. This excludes minimum bills and request costs. Changes to memory and disk can dominate this estimate.

## Check the numbers

Download the [measurement archive](https://github.com/mertozgun/nano-ortam/releases/download/v0.17.0/measurements.zip) and run `python3 recount.py` in the extracted directory. See `development.csv`, `forks.csv`, `density.csv`, `commits.csv`, and `storage.csv`. For average concurrency, sum each work turn's time inside the hour in `turns.csv.gz` and divide by 3,600.
