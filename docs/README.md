# Ortam docs

Ortam runs Linux sandboxes on your own server. Give each project a name. You and your agent can open the same sandbox tomorrow and keep working on the same files.

## Start here

We’ll call your first sandbox `dev`. Follow the steps yourself, or open the [install guide on ortam.dev](https://ortam.dev/docs/install/), click **Copy for agent** and tell your agent which server to use.

1. [Install Ortam](install.md) on a bare-metal Linux server and run your first command inside `dev`.
2. [Fork a web server](fork.md) so you and your agent can try different edits to the same page.
3. [Decide when to pause](lifecycle.md) and when to leave a job running.

## Work with your agent

- [Connect a chat](mcp.md) to one computer with Codex, Claude Code or another MCP client.
- [Use TypeScript](typescript.md) to run code, fork a playground and follow a background command.
- [Give each user a computer](api.md) from your app, locally or over HTTP.
- [Test fixes with Python](agents.md) in parallel. Keep the sandbox with the working fix.
- [Use the terminal](access.md) to edit files in the same sandbox or preview the app on your laptop.
- [Open the desktop](desktop.md) to watch your agent use a browser or take the keyboard yourself.

## Run Ortam

- [Maintain your server](deploy.md) or add capacity.
- [Set up S3](storage.md) and back up your key.
- [Recover a sandbox](operations.md) after a failed shutdown or a lost server.
- [Plan server capacity](performance.md) with measurements from 96 sandboxes on one server.

## Reference

- [CLI and configuration](commands.md)
- [How Ortam works](../CONTRIBUTING.md)

## Who can share a server?

Keep each deployment within one trusted team. A sandbox user has sudo inside the guest. Internet access can expose private services. Give unrelated customers separate infrastructure.

You provide the servers, storage, and access controls. If a server dies, [recovery is manual](operations.md#if-the-runner-is-lost) and requires independent storage or a backup.
