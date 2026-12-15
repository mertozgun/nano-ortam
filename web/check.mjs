import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { marked } from 'marked'

const blocks = file => marked.lexer(readFileSync(file, 'utf8'))
  .filter(t => t.type === 'code' && t.lang === 'sh')
  .map(t => t.text)
const [kvm, download, install, boot] = blocks('dist/docs/install.md')
assert.equal(install, './ortam-linux-x86_64 install s3://my-bucket/ortam')
const example = blocks('dist/docs/fork.md').join('\n')
const home = mkdtempSync(join(tmpdir(), 'ortam-docs-'))
const options = { cwd: home, env: { HOME: home, PATH: process.env.PATH }, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] }
const cli = (...args) => execFileSync(join(home, '.local/bin/ortam'), args, options)

try {
  const output = execFileSync('bash', ['-e', '-o', 'pipefail', '-c', `
    {
      ${kvm}
    } | grep -Fx 'KVM ready'
    {
      ${download}
      curl -qfsSLO "$url/{image.sh,desktop.sh}"
      shasum -a 256 -c SHA256SUMS --ignore-missing
    } > checks
    cat checks
    for file in "$asset" image.sh desktop.sh; do
      test -s "$file"
      grep -Fxq "$file: OK" checks
    done
    mkdir -p "$HOME/.local/bin"
    install -m 755 "$asset" "$HOME/.local/bin/ortam"
    export PATH="$HOME/.local/bin:$PATH"
    test "$(command -v ortam)" = "$HOME/.local/bin/ortam"
    sh image.sh
    ortam import base debian.qcow2
    ortam ls
    ${boot}
    ${example}
    ortam stop dev
  `], options)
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
