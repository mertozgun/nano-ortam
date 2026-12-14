# Your AI agent's own Linux box.

Finally got the app running? Suspend the whole sandbox with **Ortam**. Pick up tomorrow, open tabs and all.

[Install Ortam](docs/install.md) · [Read the docs](docs/README.md) · [ortam.dev](https://ortam.dev)

## One web server, two opinions.

The page says `In review`. Fork the sandbox, then suspend the original. You and your agent each get a copy of the app running on port 8000.

![After you fork dev and suspend it, the agent's copy says "Ship it!" and yours says "One more test."](docs/figures/fork.svg)

Wake `dev` and it still says `In review`. [Try it yourself](docs/fork.md).

---

Ortam runs on bare-metal Linux with KVM. Keep it to [one trusted team](docs/README.md#who-can-share-a-server).

[Build with Python](docs/agents.md) · [Join a desktop](docs/desktop.md) · [Contribute](CONTRIBUTING.md)
