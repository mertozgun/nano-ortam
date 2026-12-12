Ortam v0.9.0 density measurements, 12 December 2026

Each fresh seed used Debian, one vCPU, 768 MiB and --resumable. Run on
disposable, isolated hosts with no other VMs. The harness stops named VMs.
For Linux setup see .github/workflows/test.yml in the benchmark commits
at https://github.com/mertozgun/nano-ortam. The source under src is identical
to the release. Run pilot.py first to create 128 Python modules. Each timed
call uses the local CLI to search the modules, edit one, invalidate its bytecode,
run an assertion, and read the guest ID. No model or network API is involved.

Linux hosted KVM, separate GitHub Actions runners
kvmlog    48988592080, 6e9dded, trial.py both 16 32
loadlog   48989042501, 9926b08, load.py, including a private 64 MiB per guest
waitlog   48989553320, 8d7853e, waits.py

Hetzner CCX33, FSN1, 8 dedicated vCPU, no KVM, QEMU software emulation
baseline, sweeplog, downlog    v0.8.0, density.py then sweep.py then down.py
triallog     v0.9.0 trial.py both 16 96 on a fresh prepared seed
staggerlog, sizeslog, limitedlog    stagger.py, sizes.py, limited.py on the
same template in order. The last limits concurrent calls to six and measures
from before acquiring the slot. Workers wait 0 to 5 seconds at first and
3 to 7 seconds between calls. Six calls each. A slow call delays the next turn.
priceout     EUR rates from the project API. Server and IPv4 only.

Apple M1, 16 GiB, physicalout    physical.py on a fresh seed. Eight-worker cap.

Selected raw measurement lines only. Timings in seconds. Sizes in MiB.
summary = workers, concurrent calls, samples, median, nearest-rank p95.
wave = workers, concurrent calls, round, elapsed, individual durations.
idle = label, busy cores across host, count of QEMU processes, their combined
proportional memory share, private dirty memory, available host memory.
(qemu and (ortam lines measure process CPU directly over a quiet interval.
batch = method, total workers, fork time, time through first tasks, distinct
frozen RAM files backing workers, allocated size of those files.
work = total workers, seconds through first tasks, Linux host stats (see pilot).
JSON lines include sorted durations, peak outstanding requests, mean number
outstanding, and count above one second (slow). Starts excluded from turns.
Do not extrapolate between hosts or to large builds, browsers or busy desktops.

Two more KVM runs used independent waits. The initial attempt of 48989553320
failed with 12 SSH banner timeouts at 64 workers. waitfailure.txt preserves
the failure lines. waitlog is attempt 2. diaglog is 48990054515, f888c00,
the same workload with diagnostic output on failure. The included waits.py
is the version with diagnostics. Files named limited and sizes are Hetzner only.
comparelog is 48990584839, 782104b, compare.py. It tests live forks first
then templates at the same worker counts on a single KVM runner. A PASS before
idle seed is the separate fleet suite. Only a final PASS confirms completion.
The comparison stopped in --ephemeral after the 16 and 32 worker groups.
QEMU requested a reset for all eight workers in the sixth batch. No result
for the second half of this comparison. The diagnostic run failed on turns
0 and 1 for two workers. Do not treat the successful retry as a capacity guarantee.
