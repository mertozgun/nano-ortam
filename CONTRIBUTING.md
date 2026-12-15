# How Ortam works

A computer is a name in an encrypted store. Its latest record carries a lifetime ID, settings, a disk map, and one of three states. A **stopped** computer needs only its disk. A **suspended** one also references memory and device state. A **claimed** one has a writer.

## Follow one command

1. The [laptop CLI](cli/src/main.rs) selects an SSH alias. It shares [file and terminal handling](cli/src/access.rs) and [JSON requests](cli/src/request.rs) with the [host](src/main.rs). A preview opens a local listener for one session.
2. [fleet.rs](src/fleet.rs) runs locally or routes over SSH. A controller finds the owner in storage. For a new attachment it samples compatible runners.
3. [session.rs](src/session.rs) owns the local process, its working files, and the control socket. [disk.rs](src/disk.rs) reads the current record and claims the next revision before execution.
4. QEMU sees a block device through [nbd.rs](src/nbd.rs). Disk blocks load on demand. A flush publishes changed data through [store.rs](src/store.rs). Only one writer can create the next revision.
5. [resume.rs](src/resume.rs) coordinates pausing and continuing QEMU. [portable.rs](src/portable.rs) stores the memory map and device files. A suspended fork can reuse the same capture. Each child gets its own ID and loads its own RAM before execution.

`run` has a different commit rule. It boots a stopped disk privately and competes for the next revision only after the command succeeds. See [CLI and configuration](docs/commands.md#keep-edits-only-on-success).

## Build and test

For the standalone client, run `cargo build --locked --release -p ortam`. The client has no host dependency.

To build both binaries, install the [host dependencies](install.sh), stable Rust, the libcurl development headers, and pkg-config. Run as an unprivileged user. The tests exercise permission errors.

```sh
cargo fmt --all --check
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked --release
cargo build --locked --release
```

Run the guest suites from the repository root. They use isolated working directories. `fleet.sh` simulates the SSH hops between runners on one machine.

```sh
sh image.sh
for suite in check live resume fleet; do
  BIN=target/release/ortamd sh "$suite.sh" debian.qcow2 || exit 1
done
```

## Edit the docs

Edit the [README](README.md) or the Markdown in [docs](docs/README.md). The lists on the docs index also define the sidebar. Add new guides there. Keep links relative and put the diagrams in `docs/figures`.

Use Node 22 or later. The build checks local links and headings, then writes static files to `web/dist`.

```sh
cd web
npm ci
npm run build
```

With the Wrangler CLI installed, run `npm run dev` for a local preview. Rebuild after edits. To try the published release and the [fork tutorial](docs/fork.md) in a temporary home, run `npm test` from `web` on a Linux x86-64 server with KVM and QEMU. This downloads Debian and runs the shell examples, so review any changes to them first.

## Submit a change

Show the failing case, the behavior you want, and what you ran. For persistence changes, check both the acknowledged data and the failure path. For a speed claim, name the workload, hardware, storage, and first useful result. [The release measurements](docs/performance.md) give examples.
