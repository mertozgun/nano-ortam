# Choose a layout

Start with one bare-metal Linux server. You can run commands there or control it from your laptop. If you want to move a sandbox after a server fails, [store its disk separately](storage.md) from the start.

![One host can run Ortam and keep the store. A remote client connects by SSH. In a pool the controller and each runner use the same independent store.](figures/layouts.svg)

## One server

Follow the [installation guide](install.md). One Ortam binary handles commands, starts VMs with QEMU and manages storage. Run `ortam up dev` on that server. By default, it holds the only copy of the sandbox’s disk.

## Work from your laptop

Install Ortam and import Debian on the server. Your laptop only needs SSH and the matching [Ortam binary](https://github.com/mertozgun/nano-ortam/releases/tag/v0.18.0). Check its checksum against `SHA256SUMS` and put it on your `PATH` as `ortam`. Use a verified SSH alias for the server, here `box`.

```sh
ssh box 'ortam --version'
export ORTAM_CONTROLLER=box
ortam ls
ortam up dev
ortam exec dev -- whoami
```

You should see `base` in the list and `debian` from the sandbox. Commands now run on the server, but `ortam preview` gives you a URL you can open on your laptop. Run `unset ORTAM_CONTROLLER` to switch back to local use.

SSH must work without prompts. If `ssh box 'ortam --version'` can't find the binary, put `export PATH="$HOME/.local/bin:$PATH"` near the top of the server account’s `~/.bashrc`, before Ubuntu's early return for noninteractive shells. Run the version check again.

For frequent commands, [reuse SSH connections](https://man.openbsd.org/ssh_config#ControlMaster) with a private control socket per destination.

## A pool of servers

A **runner** hosts VMs. A **controller** reads the store and routes commands to runners over SSH. It's the same Ortam binary in both roles. Use one version everywhere.

1. [Configure a shared store and key](storage.md) on the controller and every runner. Give each a private working directory (`ORTAM_HOME`). Set the variables in their noninteractive SSH environments. Check that the volume is mounted before starting Ortam.
2. On each runner, install QEMU. Leave `ORTAM_CONTROLLER` and `ORTAM_POOL` unset. [Import Debian](install.md#import-debian-once) on one runner only.
3. On the controller, configure SSH aliases `a` and `b` for the runners. The controller must be able to sign in to each runner on its own, without prompts. Ortam disables SSH agent forwarding. Leave `ORTAM_CONTROLLER` unset. Set `ORTAM_POOL=a,b` in the environment the controller uses over SSH.
4. On your computer, use the controller's SSH alias. Pick two unused names. The first `ortam ps` checks every runner. If any runner is unreachable, the example stops before creating either copy.

```sh
export ORTAM_CONTROLLER=controller
ortam ls &&
ortam ps &&
ortam fork base left right &&
ortam ps &&
ortam inspect left &&
ortam exec right -- whoami
```

Expect two running copies and `debian`. Check the `runner` field in `inspect`. Both copies may land on the same host. Retire this test pair with `ortam delete left right`.

A replacement controller needs the same store, key, and runner aliases. Keep aliases stable while a runner owns a computer. If the runner disappears, [check ownership before recovery](operations.md).

## Match the runners

Keep CPU architectures in separate stores. Match the controller to the runners so it can recover a disk. Clients can use a different architecture. Match host OS, CPU features, acceleration, and QEMU version for suspended computers. Ortam checks a saved hardware profile before restoring memory. Test a wake on the replacement hardware before retiring a runner. Stop computers cleanly before incompatible upgrades.

Placement samples reachable runners and compares configured RAM. It doesn't reserve capacity or track real memory pressure. Allow space for bursts, working disks, temporary files, and the S3 cache. Each preview connection uses an SSH channel per hop. [Size the pool from measurements](performance.md).

Use a single trust domain. Operators with the shared key can read the stored state. Encrypt runner disks too. Working files and memory can be plaintext.
