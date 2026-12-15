# Dead simple sandboxes for AI agents.

**Ortam** gives your agent a Linux computer on your server. Run `ortam up dev` to create one called `dev`. Run it again tomorrow and your files are still there. [Watch or take over](docs/desktop.md) in your browser.

[Install Ortam](docs/install.md) · [Use TypeScript](docs/typescript.md) · [Read the docs](docs/README.md) · [ortam.dev](https://ortam.dev)

For [one trusted team](docs/README.md#who-can-share-a-server) on bare-metal Linux with KVM.

## Try two changes at once

![We pause the original sandbox, dev, with its page still set to “In review”. The two copies keep running. The agent’s page says “Ship it!” and yours says “One more test.”](docs/figures/fork.svg)

Your agent is editing the homepage. You have a different layout in mind. [Fork the sandbox](docs/fork.md) and you each get a copy with the web server already running.

## Check the original page

The example pauses `dev` while you edit the copies. Run `ortam up dev` to resume it. [Open the page on your laptop](docs/deploy.md#work-from-your-laptop) and you’ll still see `In review`.

- [Open a terminal](docs/access.md) `ortam exec dev`
- [Read the HTML](docs/access.md#transfer-files) `ortam read dev site/index.html`
- [Preview the page](docs/access.md#preview-an-app) `ortam preview dev 8000`
- [Pause the sandbox](docs/lifecycle.md#step-away) `ortam suspend dev`
