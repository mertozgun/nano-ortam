# Install Ortam

Start with one Ubuntu 24.04 x86-64 server and a private S3 bucket. The server runs your agents. Their disks live in the bucket. You can [replace the server](operations.md#if-the-runner-is-lost) if you have the encryption key.

Already have a server? [Install the CLI on your laptop](deploy.md#work-from-your-laptop).

## Check the server

Sign in as a regular user with sudo on a fresh bare-metal server. Use a dedicated account. The installer leaves existing manual installations alone.

```sh
test -c /dev/kvm && echo 'KVM ready'
```

If you don't see `KVM ready`, check that hardware virtualization is enabled.

## Install the CLI

Run the same installer on the server and your laptop. It checks the download against the release checksum.

```sh
curl -fsSL https://ortam.dev/install.sh | sh
```

If the installer prints an `export PATH` command, run it in this shell. On your laptop, [connect to the server](deploy.md#work-from-your-laptop) once setup is complete.

## Install on the server

Choose an empty prefix in your bucket. Set the [four S3 variables](storage.md#use-s3) in the server's environment. Keep credentials out of agent prompts and chat. Replace `my-bucket/ortam` with your own location.

```sh
ortam server install s3://my-bucket/ortam
```

Ortam installs QEMU, prepares a Debian 13 disk named `base` and starts a [private API](api.md#call-the-same-api-over-http). Leave `base` stopped. Each new computer starts with its own writable copy.

**Back up `~/.nano-ortam/key` off the server.** Losing both the server and that file means losing the computers. Keep the whole directory private. It also contains the S3 credentials and API token.

## Run your first command

Sign out and back in to pick up KVM access and the new command. Check storage with `ortam server status`. Then run your first command.

```sh
ortam up dev
ortam exec dev -- whoami
```

You should see `debian`. Open a shell with `ortam exec dev`, [fork a running web server](fork.md) or [connect your app](typescript.md).

For another server or a new release, follow [maintenance and expansion](deploy.md).
