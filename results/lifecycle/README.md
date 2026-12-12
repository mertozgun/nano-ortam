# What survives an agent's wait?

Measurements from December 12, 2026. All latencies include the local Ortam command. Model inference, off-host storage, remote placement and browser rendering are outside these tests.

## Waiting

In one Ortam Codex session, 1,576 completed tool calls across 13 tasks left 1,563 gaps within tasks. They totaled 14,287 of 18,168 seconds. The median was 6.65 seconds and the 95th percentile was 20.79. A 30-second timeout would have triggered 25 wakes and could have reclaimed at most 815 seconds. The estimate sums only the time beyond the timeout. A command may have launched work that continued during a gap.

For replay, eight agents used consecutive groups of 32 gaps starting every 180 entries. The included waits.txt contains only those durations in seconds. Each turn validates the previous change, edits one of 128 Python modules, checks the result and verifies the guest ID. The test samples a single developer's timing. It does not reproduce the original commands.

On an Apple M1 with 16 GiB, all 256 calls passed. Median 76 ms, p95 132 ms, maximum 636 ms. Two concurrent print statements interleaved at replaylog line 170. The result row uses durations collected in memory before printing. The usage tuples sample all matching host processes, so they cannot attribute CPU consumption to an individual agent.

## Preserving the running process

park.py checks the boot ID, disk edits and guest identity through 20 local suspend cycles. The cycle columns are index, suspend seconds, resume seconds, seconds from resume through the first correct result, allocated bytes in the sleep directory and cumulative store growth since the base import. Suspend took 378 ms at the median. Waking through a correct result took 1.24 s at the median and 1.63 s at p95. The local checkpoint directory occupied about 438 MiB. The disk store grew by 22.3 MiB in total through the final stop. A single boot from that disk took 13.02 s through the first check. It retained the edit and changed the boot ID.

Both Mac measurements used 8c8ef1c. To reproduce, use a fresh isolated home and store for each test. Import the Debian image as base, disable autosave for the experiment, put ortam on PATH and start `ortam up seed --resumable --memory 768 --cpus 1`. Run each Python script here with PYTHONPATH pointing at the benchmark repository root. These tests use disposable guests.

## Failure evidence

[Instrumented jobs](https://github.com/mertozgun/nano-ortam/actions/runs/48991900833) on two AWS-backed GitHub runners used the same Intel CPU model and Ubuntu image. The template workload logged 11 KVM entry errors. All six failed guests queried twice were stopped in internal-error. The live fork workload logged two KVM entry errors and two failed calls at 48 workers. The two observed logs here contain selected diagnostic lines. [Another project reproduced this failure without Ortam](https://github.com/actions/runner-images/issues/15441).

Run state.py on a machine with qemu-system-x86_64. This is a separate, controlled test with two blank VMs. The only difference between runs is shutting down the source before stopping it. Both migrations complete, and both parents resume. Only the child of the failed parent requires a reset. This demonstrates how a bad capture spreads. The original eight-child failure lacked a source state trace, so its initiating event remains uncertain.

## Continuous editing with a database

[Both runs](https://github.com/mertozgun/nano-ortam/actions/runs/48992586521) used soak.py at 7526861. Its runtime code matches 7fe3109. Only the unit test changed between the two revisions. Each worker completed 72 transactions, one every 3–7 seconds plus command time. Each turn checked the previous row count and agent ownership, inserted JSON, committed, ran SQLite quick_check, edited and tested Python, and checked the VM identity. All IDs were distinct. A synchronized burst followed.

| Host | Workers | Turns | Duration | Staggered p95 | Burst p95 | VM memory share after turns |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Azure hosted KVM | 16 | 1,152 | 380 s | 85.41–85.92 ms | 247 ms | 959 MiB |
| AWS hosted KVM | 32 | 2,304 | 378 s | 57.11–57.15 ms | 296 ms | 1,835 MiB |

Different hosts prevent a direct speed comparison. Both finished all checks and returned to zero QEMU processes. The results describe these coding tasks over minutes. They do not measure production uptime, heavier applications or security between mutually untrusted tenants.

Python threads interleaved stdout for four timings at 16 workers and two at 32. The script below computes bounds by assigning all missing values to the fastest or slowest end of the sorted observations. The command could exceed a second even on a passing run. The intact records include 15 and 30 such turns respectively.

## Real guest regression

Run fault.py and forkfault.py separately with fresh disposable seeds as above. These scripts tell QEMU to retain the guest after shutdown, power off that guest and verify its state before attempting capture. Both use a two-second guest timer with 100 ms accuracy. The first baseline attempt used default timer accuracy and never reached the required state within the test window. It was excluded. The old logs below end before the expected assertion traceback.

| Command after shutdown | 8c8ef1c | 7fe3109 |
| --- | --- | --- |
| template | Captured, but refused publication when parent login failed | Rejected before capture |
| fork two workers | Both children launched and required reset | Zero children launched |
| Parent status after either command | running, login unconfirmed | shutdown |

See oldfork, newfork, oldfault and newfault. A synthetic monitor regression also covers internal-error, checks that a local checkpoint survives failed restoration and rejects attempts to migrate or continue a failed VM. These checks protect checkpoint integrity. They cannot repair a host that stops executing guests.
