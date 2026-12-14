# Fork a running web server

You want to change a page your agent is working on. A fork gives you a copy of the whole sandbox, including the web server that’s already running. You can try your edit without touching the agent’s files.

Use the sandbox named `dev` from [installation](install.md). Run these commands on your Linux server. You’ll edit two copies, then open the original to check that it hasn’t changed.

## Start the server

Create `site/index.html` with the words `In review`. Start Python in the background so it keeps serving the page after the command returns.

```sh
ortam up dev &&
ortam exec dev -- mkdir site &&
echo 'In review' | ortam write dev site/index.html &&
ortam exec dev -- systemd-run \
  --user --quiet --service-type=exec \
  python3 -m http.server 8000 \
  --bind 127.0.0.1 --directory site
```

## Try two edits

The copies are named `agent` and `human`. Both can use port 8000 because each has its own network. We’ll pause `dev` to prove the copies can serve requests on their own.

Check `ortam ls` first. Both names must be free. To explore the copies yourself, leave out the `ortam delete` line. It deletes both copies after the two requests succeed, without checking the page text.

```sh
(
  set -e
  ortam fork dev agent human
  ortam suspend dev

  echo 'Ship it!' | ortam write agent site/index.html
  echo 'One more test.' | ortam write human site/index.html

  ortam exec agent -- curl -fsS localhost:8000
  ortam exec human -- curl -fsS localhost:8000
  ortam delete agent human
)
```

You should get two different answers.

```text
Ship it!
One more test.
```

## Wake the original

```sh
ortam up dev &&
ortam exec dev -- curl -fsS localhost:8000
```

You should see `In review`. You started Python once, before the fork. When you resumed `dev`, that same server answered with the original page.

Leave `dev` running to [preview the page](access.md#preview-an-app). When you’re done, [suspend it](lifecycle.md#step-away) to keep the web server ready to resume, or run `ortam stop dev` to keep just the files.

You can use the same trick to [test two fixes in parallel](agents.md) and keep the passing copy for review.
