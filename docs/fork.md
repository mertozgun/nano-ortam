# Fork a running web server

Ask your agent to fork a running web server and edit both copies. One Python launch should give you three different answers on port 8000.

> Show me the response from each copy and the original. Only delete the two copies you created. Leave `dev` running.

Use the fresh `dev` sandbox from [installation](install.md). Run the commands on the host. The sandbox can stay offline.

## Start the server

Create a page that says `In review`. Python keeps serving it inside `dev` after the command returns.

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

Fork `dev` into `agent` and `human`, then suspend `dev`. Both copies already have Python listening on port 8000. Each has its own files.

Check `ortam ls` first. The names `agent` and `human` must be free. The last command deletes both copies if both HTTP requests succeed, even if the answers are wrong. Omit `ortam delete` to inspect them yourself.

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

Expect `In review`. Neither edit touched the original page. The same Python process resumed and answered the request.

Run `ortam stop dev` to shut down Linux and keep the files. To keep the server ready to resume, [suspend the computer](lifecycle.md#step-away).

You can use the same trick to [test two fixes in parallel](agents.md) and keep the passing copy for review.
