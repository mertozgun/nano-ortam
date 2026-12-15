# Give a chat its own computer

Keep your agent on your laptop. Give it a shell and a view of one Linux desktop through the Model Context Protocol (MCP). Two chats can edit the same path in different computers without overwriting each other.

## Start a chat

[Connect your laptop](deploy.md#work-from-your-laptop) with Ortam v0.26 or later. This example uses `jq` to read the computer ID. Run it once in the terminal where you want to start your agent.

```sh
computer=$(ortam up dev --json | jq -er '"\(.name)@\(.id)"')
echo "$computer"
```

Save the whole value with the chat. The ID stays the same across restarts. If someone deletes `dev` and creates a new one, the old ID stops working.

For **Codex CLI**, start a chat with this setting for just this process.

```sh
codex -c "mcp_servers.ortam={command='ortam',args=['mcp','$computer'],required=true}"
```

For **Claude Code**, pass the same command as JSON.

```sh
claude --mcp-config "{\"mcpServers\":{\"ortam\":{\"command\":\"ortam\",\"args\":[\"mcp\",\"$computer\"]}}}"
```

Try this prompt and review the tool call before approving it.

> Use only the Ortam shell. Run uname -s and pwd, then write “hello” to greeting.txt in that directory.

Expect `Linux` and `/home/debian`. Check the file yourself with `ortam read "$computer" greeting.txt` after the agent exits.

**The agent's built-in tools still run locally.** Keep local permissions narrow. If you build the client, expose only the tools you want the agent to use. Anyone with your SSH access can still reach other computers. Use Ortam within [one trusted team](README.md#who-can-share-a-server).

## Open another chat

[Prepare a base and fork it](desktop.md#give-each-chat-its-own-desktop). In each terminal, use a different child name in place of `dev` above. Give each chat its own process. A global MCP setting would send every chat to the same computer.

For a browser task, run `ortam desktop "$computer" start` first. Ask the agent to open Chromium on display `:99`, look at the screenshot and use `xdotool` to interact. [Watch or take control](desktop.md#watch-or-take-control) in another terminal.

## Return to a chat

Run `ortam up "$computer"` with the saved ID to start or resume that computer. Pass the same MCP setting when you resume your agent's conversation. Ortam keeps the files. Your agent keeps the conversation.

In an app, store the SSH alias and full computer ID alongside the agent's session ID. Launch `ortam mcp NAME@ID` with `ORTAM_CONTROLLER` set to that alias. The process reads and writes MCP messages on standard input and output. It opens no listener.

- `shell` runs a fresh `sh` command in the guest home directory with `DISPLAY=:99`. Pass `command` and optional text `stdin`. The result includes the exit code, stdout and stderr. Use [file transfer](access.md#transfer-files) for binary data.
- `screenshot` takes no arguments and returns a PNG of the running desktop.

Calls run one at a time. Keep each request, including JSON, under 12 MiB. Ortam caps stdout and stderr at 12 MiB each. Use [background jobs](access.md#leave-a-job-running) for long tasks. Closing a chat or losing a reply doesn't undo work. Check the result before retrying. Headless clients need an approval policy that works without an interactive prompt.
