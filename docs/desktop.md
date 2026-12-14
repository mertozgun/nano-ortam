# Open a desktop

Want to see what your agent typed before it hits Submit? Open its desktop in your browser. You can watch without sending input or take over the keyboard and mouse.

Ask your agent to start the display and open the app there. Run the viewer on your own laptop. Keep its private URL out of the chat.

If you just want to try the app, [open a preview](access.md#preview-an-app) in your own browser. You can skip the desktop setup.

![Chromium and a terminal on the same Ortam desktop. The reviewer has typed a note without submitting it.](figures/desktop.png)

## Start a display

Use [your laptop as the client](deploy.md#work-from-your-laptop). Keep the verified `desktop.sh` from the [release](install.md#download-the-release) there. Set `ORTAM_CONTROLLER` in each terminal. The desktop runs on the Linux server. Only the viewer runs in your browser.

This example gives the sandbox 2 GiB of RAM and internet access to install packages.

```sh
ortam up studio --internet --memory 2048
sh desktop.sh studio install
sh desktop.sh studio start
```

Install once. After a fresh boot, run `start` again. The desktop terminal shares the `main` tmux session with `ortam exec studio`.

## Watch or take control

Run `sh desktop.sh studio watch`. Open the local URL it prints and leave the command running. In a second terminal, run `sh desktop.sh studio control` and open that URL in another tab.

Both tabs show the same 1024 × 768 display. The control tab lets you type and click, including in the terminal. Pause your agent before taking over.

A trusted teammate with [controller access](deploy.md#work-from-your-laptop) can run `sh desktop.sh studio watch` on their own laptop. **Only the watch tab is read-only.** Your teammate can still use the CLI to run commands or take control.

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

```sh
sh desktop.sh studio screen > screen.png
sh desktop.sh studio key Return > after.png
```

The second command sends a key to the focused window through xdotool. A screenshot can arrive before an app repaints. Check the result before the next action.

To end the display and invalidate both passwords, run `ortam exec studio -- sudo systemctl stop desktop`. This can end a tmux server that the desktop started.
