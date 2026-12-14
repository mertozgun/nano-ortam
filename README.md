# Dead simple sandboxes for AI agents.

Run **Ortam** on one Linux server. `ortam up dev` starts or resumes your agent’s sandbox. [Watch or take over](docs/desktop.md) in your browser.

[Install Ortam](docs/install.md) · [Read the docs](docs/README.md) · [ortam.dev](https://ortam.dev)

For [one trusted team](docs/README.md#who-can-share-a-server) on bare-metal Linux with KVM.

## One web server, two opinions.

![The original dev sandbox still says “In review”. The agent’s copy says “Ship it!” and yours says “One more test.”](docs/figures/fork.svg)

[Fork a web server](docs/fork.md) and edit both copies. When you wake `dev`, the original still says `In review`.

## Back in dev

Leave the original running after the fork tutorial. To preview the page, [run the CLI on your laptop](docs/deploy.md#work-from-your-laptop).

- [Open a terminal](docs/access.md) `ortam exec dev`
- [Read the original page](docs/access.md#transfer-files) `ortam read dev site/index.html`
- [Preview the server](docs/access.md#preview-an-app) `ortam preview dev 8000`
- [Pause the sandbox](docs/lifecycle.md#step-away) `ortam suspend dev`
