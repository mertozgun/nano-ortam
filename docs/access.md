# Work alongside your agent

Run `ortam exec dev` to open a terminal in the sandbox named `dev`. If your agent edits a file, you can open it right there. Want to try a change without getting in the way? [Make a copy](fork.md).

We’ll use a separate sandbox called `work` below so you can follow along without changing `dev`. Run the commands on the server or [connect from your laptop](deploy.md#work-from-your-laptop).

## Run a command

```sh
ortam up work
ortam exec work -- pwd
ortam exec work -- sh -c 'printf "%s\n" "$HOME"'
```

Both commands print `/home/debian`. Everything after `--` is an argument to the guest program. Use `sh -c` for pipes, redirection, or expansion inside Linux. A failed command can still change files.

`exec` forwards standard input. In a script piped to a shell, a guest command can consume the next lines of the script. If the command needs no input, redirect it from `/dev/null`, as in `ortam exec work -- pwd </dev/null`.

## Transfer files

```sh
printf 'one\ntwo\n' > notes.txt
ortam write work notes.txt < notes.txt
ortam exec work -- wc -l notes.txt
ortam read work notes.txt > copy.txt
cmp notes.txt copy.txt
```

Expect `2 notes.txt` and no output from `cmp`. Paths in the guest start in the Debian home directory unless absolute. Create parent directories first.

`write` stages the input on your machine, checks the byte count in the guest, replaces the destination, and syncs its filesystem. Regular files keep their permission bits. A symlink gets replaced. A pipe can end early if the producer fails, so check the source before overwriting important files.

## Preview an app

If your agent already has a site running on port 8000 in `dev`, [connect from your laptop](deploy.md#work-from-your-laptop) and run `ortam preview dev 8000` there. Open the URL it prints. Only your laptop can reach that address.

To try it with a sample page instead, run these commands on your laptop with `ORTAM_CONTROLLER` set. They start a site in a sandbox called `work`. The sandbox can stay offline.

```sh
ortam up work
ortam exec work -- mkdir public
echo 'Hello from work' | ortam write work public/index.html
ortam exec work -- systemd-run --user --quiet --unit=web \
  python3 -m http.server 8000 --bind 127.0.0.1 --directory public
ortam preview work 8000
```

Open the printed URL and look for **Hello from work**. If the page fails, check the server with `ortam exec work -- systemctl --user status web`. The URL alone only tells you Ortam opened the connection on your laptop.

Keep the command open. Ctrl+C closes the listener. The server keeps running until you stop it with `ortam exec work -- systemctl --user stop web` or shut down Linux.

A preview forwards up to 32 simultaneous TCP connections. Other programs on your machine can reach it. Use a separate browser profile without private cookies and keep the listener local.

Existing connections can break during suspension. If you keep the listener open, reload after wake. Reopen the preview after a fresh boot. To see the agent’s actual browser tab, [join its desktop](desktop.md).

## Leave a job running

A plain command can end when the connection drops. On the supplied Debian image, start a background job with `systemd-run`. It works offline. Give each job a fresh name and fresh output files.

```sh
ortam exec work -- systemd-run --user --quiet --unit=check \
  sh -c 'sha256sum notes.txt > check.log 2>&1; echo $? > check.status'
```

You can disconnect now. When you return, check for a result. Starting a job doesn't tell you when it finished.

```sh
ortam exec work -- sh -c '
  if test -s check.status; then
    cat check.log check.status
  else
    echo "No result yet"
  fi'
```

Expect a checksum followed by `0`. If there's no result, check the log with `ortam read work check.log`. Don't start a second copy until you know what happened to the first.

## Rejoin a terminal

`ortam exec work` opens a shell. For a terminal that survives a disconnect, install tmux in the guest. The example below reboots `work` with internet access, which ends running processes and can expose private services to the guest.

```sh
ortam stop work
ortam up work --internet
ortam exec work -- sudo apt-get update
ortam exec work -- sudo apt-get install -y tmux
ortam exec work
```

Press Ctrl+B, then D to detach. Run `ortam exec work` again to attach to the same `main` session. Use `ortam exec work --tty -- bash` for a separate, temporary shell.

Run `ortam stop work` when you only need the files.
