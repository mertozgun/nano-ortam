# A computer your AI agent keeps.

**Ortam** gives each agent a Linux sandbox on your servers. Set up a repo once. Open a shell alongside your agent or fork the running computer to try two fixes.

[Install Ortam](docs/install.md) · [Read the docs](docs/README.md) · [ortam.dev](https://ortam.dev)

![One running web server, two independent copies. The agent's page says “Ship it!” and the human's says “One more test.”](docs/figures/fork.svg)

## Fork a running web server

[Install Ortam](docs/install.md) on a bare-metal Linux server with KVM. Run these commands on the host to serve a page from the `dev` sandbox you created during setup.

```sh
ortam up dev &&
ortam exec dev -- mkdir site &&
echo 'In review' | ortam write dev site/index.html &&
ortam exec dev -- systemd-run \
  --user --quiet --service-type=exec \
  python3 -m http.server 8000 \
  --bind 127.0.0.1 --directory site
```

Fork `dev` and suspend the original. You and your agent each get a running server and your own copy of the page.

Use fresh names. This block deletes both copies after the two requests succeed.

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

You started Python once. Both copies answered on port 8000. What does the original say?

```sh
ortam up dev &&
ortam exec dev -- curl -fsS localhost:8000
```

It still serves `In review`. The same Python process picked up where it left off.

Run `ortam stop dev` to shut down Linux and keep the files. To keep the process too, [suspend it](docs/lifecycle.md#step-away) instead.

## Run it on your own servers

Start with [one server](docs/deploy.md) and add more as you need them. By default, the disk lives on the server. To recover after losing a server, put the disk on [an independent volume or S3](docs/storage.md).

Use Ortam within one trusted team. Guests have sudo. Internet access can reach private services. Keep unrelated customers on separate infrastructure.

[Build an agent workflow](docs/agents.md) · [Share a desktop](docs/desktop.md) · [Measurements](docs/performance.md) · [Contribute](CONTRIBUTING.md) · [AGPL-3.0-only](LICENSE)
