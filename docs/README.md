# Ortam docs

A sandbox is a whole Debian computer. Give it a name and it keeps its files until you delete it. You decide when it runs, when it sleeps, and who gets a copy.

## Start here

- [Install Ortam](install.md) on a bare-metal Linux server and boot your first sandbox.
- [Fork a web server](../README.md#fork-a-running-web-server) and compare two edits.
- [Choose what survives](lifecycle.md) a shutdown, a suspension, or a fork.

## Build with Ortam

- [Test two fixes](agents.md) in parallel from Python.
- [Use the terminal](access.md), transfer files, and preview an app.
- [Open a desktop](desktop.md) to watch or control a browser.

## Run Ortam

- [Choose a layout](deploy.md) for one server or a pool.
- [Set up storage](storage.md) on disk, an independent volume, or S3.
- [Recover a computer](operations.md) after an interruption or a lost server.
- [Size a host](performance.md) using the v0.17 trials.

## Reference

- [CLI and configuration](commands.md)
- [How Ortam works](../CONTRIBUTING.md)

## Is it a fit?

Use Ortam when a task outlives a terminal or when an agent needs a copy of a working system. If all you need is two source trees, [Git worktrees](https://git-scm.com/docs/git-worktree) take less setup.

Ortam is self-hosted. You supply compute, storage, and access controls. Use it with trusted users, workloads, and operators. A guest has sudo, and internet access can reach private services. This release has no tenant boundary or automatic failover.
