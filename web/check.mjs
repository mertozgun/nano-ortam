import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { marked } from 'marked'

const blocks = file => marked.lexer(readFileSync(file, 'utf8'))
  .filter(t => t.type === 'code' && t.lang === 'sh')
  .map(t => t.text)
assert.equal(blocks('dist/docs/deploy.md')[0], 'curl -fsSL https://ortam.dev/install.sh | sh')
const download = blocks('dist/docs/deploy.md').find(code => code.startsWith('asset='))
const [kvm, install, boot] = blocks('dist/docs/install.md')
assert.equal(install, 'curl -fsSL https://ortam.dev/install.sh | sh -s -- server s3://my-bucket/ortam')
const example = blocks('dist/docs/fork.md').join('\n')
const home = mkdtempSync(join(tmpdir(), 'ortam-docs-'))
const options = { cwd: home, env: { HOME: home, PATH: process.env.PATH }, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] }
const host = process.env.BIN || join(home, 'ortamd-linux-x86_64')
const cli = (...args) => execFileSync(host, ['__client', ...args], options)

try {
  const output = execFileSync('bash', ['-e', '-o', 'pipefail', '-c', `
    {
      ${kvm}
    } | grep -Fx 'KVM ready'
    {
      ${process.env.BIN ? '' : download}
      ${download.replace('asset=ortamd-', 'asset=ortam-')}
      curl -qfsSLO "$url/{image.sh,desktop.sh}"
      shasum -a 256 -c SHA256SUMS --ignore-missing
    } > checks
    cat checks
    for file in "$asset" image.sh desktop.sh; do
      test -s "$file"
      grep -Fxq "$file: OK" checks
    done
    cli="$HOME/.local/bin/ortam"
    sh "$1"
    cmp "$asset" "$cli"
    rm "$cli"
    sh "$1"
    cmp "$asset" "$cli"
    echo previous > "$cli"
    sh "$1"
    cmp "$asset" "$cli"
    mkdir -p manual/.local/bin
    echo custom > manual/.local/bin/ortam
    if HOME="$PWD/manual" sh "$1"; then exit 1; fi
    grep -Fxq custom manual/.local/bin/ortam
    mkdir -p server/.nano-ortam/releases
    if HOME="$PWD/server" sh "$1"; then exit 1; fi
    test ! -e server/.local/bin/ortam
    export PATH="$HOME/.local/bin:$PATH"
    test "$(command -v ortam)" = "$HOME/.local/bin/ortam"
    sh image.sh
    "$2" import base debian.qcow2
    host=$2
    ortam() { "$host" __client "$@"; }
    ortam ls
    ${boot}
    ${example}
    ortam stop dev
  `, 'bash', join(import.meta.dirname, 'dist/install.sh'), host], options)
  process.stdout.write(output)
  assert.deepEqual(output.trimEnd().split('\n').slice(-4), ['debian', 'Ship it!', 'One more test.', 'In review'])
  assert.equal(cli('ps'), '')
} finally {
  if (existsSync(join(home, '.nano-ortam')) && cli('ps')) {
    cli('delete', 'dev', 'agent', 'human')
    assert.equal(cli('ps'), '', 'Cannot confirm cleanup in ' + home)
  }
  rmSync(home, { recursive: true })
}
