# Open a desktop

Run `ortam desktop studio watch` on [your laptop](deploy.md#work-from-your-laptop) to see the desktop of a running computer called `studio`. Open the local URL it prints and leave the command running. The watch tab can't send keystrokes or clicks.

Ask your agent to open its app on display `:99`. If you just want to try a web app in your own browser, [open a preview](access.md#preview-an-app).

![Chromium and a terminal on the same Ortam desktop. The reviewer has typed a note without submitting it.](figures/desktop.png)

## Start a display

For a new computer, give it internet access to install the desktop packages. This example gives it 2 GiB of RAM for Chromium.

```sh
ortam up studio --internet --memory 2048
ortam desktop studio watch
```

Both `watch` and `control` install missing packages and start the display if needed. After installation, the desktop works offline. The terminal on the desktop shares the `main` tmux session with `ortam exec studio`.

To prepare a computer without opening a viewer, run `ortam desktop studio install` for packages only or `ortam desktop studio start` to start the display too.

## Give each chat its own desktop

Keep your coding agent on your laptop. [Connect to the server](deploy.md#work-from-your-laptop) once, then prepare a computer called `work` with the tools and project files every chat needs.

```sh
ortam up work --internet --memory 2048
ortam desktop work install
ortam exec work -- sudo apt-get install -y --no-install-recommends chromium
ortam stop work
ortam fork work --offline chat1 chat2 chat3 chat4 chat5
```

Stopping first gives each copy a fresh boot. Use `--internet` instead of `--offline` if the copies need outbound access. Check [what the network can reach](commands.md#start-and-stop).

Give each chat a different name. For example, tell the third chat “Do all work in `chat3`. Use `ortam exec chat3 -- …` for commands and `ortam desktop chat3 start` before opening Chromium on display `:99`.” To follow along, run `ortam desktop chat3 watch`.

The name is an instruction to the agent. A chat with your SSH access can reach the other computers too. Forks copy files, including any secrets in them. Keep personal logins out of `work` and sign in separately where needed.

## Watch or take control

Pause your agent before taking over. In a second terminal with the same controller settings, run the following command and open the URL in another tab.

```sh
ortam desktop studio control
```

Both tabs show the same 1024 × 768 display. The control tab lets you type and click, including in the terminal. **Only the watch tab is read-only.** A teammate with controller access can still use the CLI to run commands or take control.

Keep both URLs private. They include passwords. Closing a tab disconnects that viewer. Ctrl+C stops its local listener.

## Drive Chromium

Install the browser separately. Create a page with a form. Have JavaScript change the title when it loads.

```sh
ortam exec studio -- sudo apt-get install -y --no-install-recommends chromium
ortam write studio index.html <<'HTML'
<!doctype html>
<title>Review a change</title>
<style>
body { margin: 3rem auto; max-width: 32rem; font: 20px/1.5 sans-serif; color: #141412 }
input { font: inherit; padding: 8px; width: 90% }
</style>
<label>Review note<br><input id="note" placeholder="Leave a note"></label>
<script>document.title = 'Ready for review'</script>
HTML
```

To test the page without opening a window, render it in headless Chromium. Look for `<title>Ready for review</title>` in the output.

```sh
ortam exec studio -- chromium --headless --dump-dom file:///home/debian/index.html
```

To see the page on the desktop, start Chromium on display `:99`.

```sh
ortam exec studio -- systemd-run --user --quiet --setenv=DISPLAY=:99 \
  chromium --no-first-run --no-default-browser-check \
  --window-size=650,416 --window-position=312,294 \
  --app=file:///home/debian/index.html
```

Type a note in the control tab. Check that the watch tab sees it. Run `ortam suspend studio` and `ortam up studio`. Reload both URLs with their listeners still open. In the v0.17.0 test the unsent note was still there.

## Capture the screen

With the display running, capture a screenshot or send an action and save the result.

```sh
ortam desktop studio screen > screen.png
ortam desktop studio key Return > after.png
```

The second command sends a key to the focused window through xdotool. A screenshot can arrive before an app repaints. Check the result before the next action.

To end the display and invalidate both passwords, run `ortam exec studio -- sudo systemctl stop desktop`. This can end a tmux server that the desktop started.
