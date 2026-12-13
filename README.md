# Dead simple sandboxes for AI agents *(and humans!)*

**Ortam** gives each agent a persistent Linux computer on your own servers. You can share a terminal, a browser, even a half-filled form. Can’t agree on a fix? Fork the whole computer and try both.

[Install Ortam](docs/install.md) · [Read the docs](docs/README.md) · [ortam.dev](https://ortam.dev)

![One web server, two independent copies. The agent's page says “Ship it!” and the human's says “One more test.”](docs/figures/fork.svg)

## Fork a running web server

[Install Ortam](docs/install.md) on a bare-metal Linux server with KVM. Use the fresh `dev` sandbox from setup. Run this on the server to start a tiny website.

```sh
ortam up dev &&
ortam exec dev -- mkdir site &&
echo 'In review' | ortam write dev site/index.html &&
ortam exec dev -- systemd-run \
  --user --quiet --service-type=exec \
  python3 -m http.server 8000 \
  --bind 127.0.0.1 --directory site
```

Now fork the running server. Each reviewer edits the same file in their own copy. This block stops on error and deletes the two test copies after both requests succeed. Use fresh names.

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

```text
Ship it!
One more test.
```

Same port, different answers. You started Python once. Wake the original and ask it, too.

```sh
ortam up dev &&
ortam exec dev -- curl -fsS localhost:8000
```

It still serves `In review`. Run `ortam stop dev` to shut down Linux and keep the files.

## Before you deploy

Run Ortam on [one server or a pool](docs/deploy.md). By default the disk lives on the server. To recover after losing it, use [independent storage](docs/storage.md).

Use Ortam within one trusted team. Guests have sudo. Internet access can reach private services. Keep unrelated customers on separate infrastructure.

[Build an agent workflow](docs/agents.md) · [Share a desktop](docs/desktop.md) · [Measurements](docs/performance.md) · [Contribute](CONTRIBUTING.md) · [AGPL-3.0-only](LICENSE)
