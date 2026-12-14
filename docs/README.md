# Ortam docs

Give your AI agent a persistent Linux sandbox on your own server. You can work in the same terminal, watch its browser, or fork a copy for yourself.

## Start here

Pick one bare-metal Linux server. Give your agent the install guide and tell it which server to use. It can do the setup over SSH. You decide where the files should live.

1. [Install Ortam](install.md) and check that `whoami` returns `debian` inside `dev`.
2. [Fork a web server](fork.md) and change two copies without touching the original.
3. [Choose what survives](lifecycle.md) when you disconnect, suspend, or stop.

## Work with your agent

- [Run tests from Python](agents.md) on two agents’ fixes in parallel. Keep the sandbox that passes.
- [Use the terminal](access.md) to edit files in the same sandbox or preview the app on your laptop.
- [Join the desktop](desktop.md) to watch your agent work. Pause the agent before you take the keyboard.

## Run Ortam

- [Choose a layout](deploy.md) for one server or a pool.
- [Set up storage](storage.md) on local disk, a separate volume, or S3.
- [Recover a sandbox](operations.md) after a failed shutdown or a lost server.
- [Size a host](performance.md) using measured workloads and costs.

## Reference

- [CLI and configuration](commands.md)
- [How Ortam works](../CONTRIBUTING.md)

## Who can share a server?

Keep each deployment within one trusted team. A sandbox user has sudo inside the guest. Internet access can expose private services. Give unrelated customers separate infrastructure.

You provide the servers, storage, and access controls. If a server dies, [recovery is manual](operations.md#if-the-runner-is-lost) and requires independent storage or a backup.
