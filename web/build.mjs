import { hash } from 'node:crypto'
import { copyFileSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { basename, dirname, join, relative, resolve } from 'node:path'
import GithubSlugger from 'github-slugger'
import { marked } from 'marked'

process.chdir(import.meta.dirname)

const repo = 'https://github.com/mertozgun/nano-ortam'
const origin = 'https://ortam.dev'
const read = file => readFileSync(file, 'utf8')
const version = read('../Cargo.toml').match(/^version = "(.+)"/m)[1]
const docs = readdirSync('../docs').filter(f => f.endsWith('.md')).map(f => 'docs/' + f)
const book = new Map()
const files = new Set(['mark.svg', '_redirects', 'install.sh'])
const headers = [read('_headers').trimEnd()]
const search = []
const escape = s => s.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('"', '&quot;')

function output(path, data) {
  const dest = join('dist', path)
  mkdirSync(dirname(dest), { recursive: true })
  writeFileSync(dest, data)
}

function asset(file) {
  const data = read(file)
  const path = `static/${hash('sha256', data).slice(0, 12)}/${file}`
  output(path, data)
  headers.push(`/${path}\n  Cache-Control: public, max-age=31536000, immutable`)
  return '/' + path
}

for (const file of ['README.md', ...docs, 'CONTRIBUTING.md']) {
  const slug = basename(file, '.md').toLowerCase()
  const route = file === 'README.md' ? '/' : slug === 'readme' ? '/docs/' : `/docs/${slug}/`
  const source = read('../' + file)
  const tokens = marked.lexer(source)
  const slugger = new GithubSlugger()
  const headings = tokens.filter(t => t.type === 'heading')
  if (tokens[0].depth !== 1 || headings.filter(t => t.depth === 1).length !== 1) throw Error(file + ' needs one title')
  for (const h of headings) {
    h.text = h.tokens.map(t => t.text).join('')
    h.id = slugger.slug(h.text)
  }
  const description = tokens.find(t => t.type === 'paragraph').tokens.map(t => t.text).join('')
  book.set(file, { file, route, source, tokens, headings, title: headings[0].text, description })
}

function resolveLink(page, href, image) {
  if (href.startsWith('https://') && !image) return href
  const [path, fragment] = href.split('#')
  const file = path ? relative('..', resolve('..', dirname(page.file), path)) : page.file
  if (image && /^docs\/figures\/[\w-]+\.(svg|png)$/.test(file)) {
    files.add('../' + file)
    return '/' + file
  }
  if (file === 'LICENSE' || file === 'install.sh' || /^(?:cli\/)?src\/\w+\.rs$/.test(file)) {
    read('../' + file)
    return `${repo}/blob/main/${file}`
  }
  const target = book.get(file)
  if (image || !target || (fragment && !target.headings.some(h => h.id === fragment))) {
    throw Error(`${page.file}: broken link ${href}`)
  }
  return target.route + (fragment ? '#' + fragment : '')
}

for (const page of book.values()) {
  marked.walkTokens(page.tokens, t => {
    if (t.type === 'html') throw Error(page.file + ' contains raw HTML')
    if (t.type === 'link' || t.type === 'image') t.href = resolveLink(page, t.href, t.type === 'image')
  })
  page.sections = []
  let section
  for (const token of page.tokens) {
    if (token.type === 'heading') {
      section = { page: page.title, heading: token.text, url: page.route + (token.depth === 1 ? '' : '#' + token.id), text: '', terms: [] }
      page.sections.push(section)
    } else {
      section.text += token.raw
      if (token.lang === 'text') section.terms.push(...(token.text.match(/^ortam [a-z]+/gm) ?? []))
      if (token.type === 'table') {
        for (const [name] of token.rows) {
          for (const t of name.tokens) if (t.type === 'codespan') section.terms.push(t.text.toLowerCase())
        }
      }
    }
  }
}

const index = book.get('docs/README.md')
const navigation = [{ label: 'Overview', href: index.route }]
let group
for (const token of index.tokens) {
  if (token.type === 'heading') group = token.text
  if (token.type !== 'list') continue
  navigation.push({ label: group })
  for (const item of token.items) {
    const link = item.tokens[0].tokens[0]
    if (link.type !== 'link') throw Error('Start each guide entry with a link')
    navigation.push({ label: link.text, href: link.href })
  }
}
for (const { route } of book.values()) {
  if (route !== '/' && !navigation.some(entry => entry.href === route)) throw Error('Missing guide in docs/README.md: ' + route)
}

marked.use({ renderer: {
  image({ href, text }) {
    const data = readFileSync('..' + href)
    const [width, height] = href.endsWith('.png')
      ? [data.readUInt32BE(16), data.readUInt32BE(20)]
      : data.toString().match(/<svg [^>]*width="(\d+)" height="(\d+)"/).slice(1)
    return `<img src="${href}" width="${width}" height="${height}" alt="${escape(text)}">`
  },
  heading({ depth, id, tokens }) {
    const text = this.parser.parseInline(tokens)
    return `<h${depth} id="${id}">${depth === 1 ? text : `<a href="#${id}">${text}</a>`}</h${depth}>`
  }
}})

function links(items, route) {
  return items.map(({ label, href, nested }) => href
    ? `<a href="${href}"${nested ? ' class="nested"' : ''}${href === route ? ' aria-current="page"' : ''}>${escape(label)}</a>`
    : `<strong>${escape(label)}</strong>`).join('')
}

function home({ tokens }) {
  const i = tokens.findIndex(t => t.type === 'paragraph' && t.tokens.some(link => link.href === origin))
  const actions = tokens[i]?.tokens
  if (!actions?.every(t => t.type === 'link' || t.text.trim() === '·')) {
    throw Error('Keep the README links to the guides and ' + origin + ' on their own line')
  }
  const example = tokens.findIndex(t => t.type === 'heading' && t.depth === 2)
  if (example <= i) throw Error('Start the README example with a second-level heading')
  const tasks = tokens.findIndex((t, i) => i > example && t.type === 'heading' && t.depth === 2)
  if (tasks < 0) throw Error('Follow the README example with links to the guides')
  const choices = actions.filter(t => t.type === 'link' && t.href !== origin)
  return `<main id="main" class="home">
    <article>
      <div>
        ${marked.parser(tokens.slice(0, i))}
        <nav class="actions">${links(choices.map(t => ({ label: t.text, href: t.href })))}</nav>
        ${marked.parser(tokens.slice(i + 1, example))}
      </div>
      <div class="example">${marked.parser(tokens.slice(example, tasks))}</div>
      <section class="tasks">${marked.parser(tokens.slice(tasks))}</section>
    </article>
  </main>`
}

function guide(page) {
  const first = page.tokens.findIndex(t => t.type === 'paragraph') + 1
  const menu = links(navigation, page.route)
  const sections = page.headings.slice(1).map(h => ({ label: h.text, href: '#' + h.id, nested: h.depth > 2 }))
  const contents = links(sections)
  return `<main class="guide">
    <nav class="menu" aria-label="Guides">${menu}</nav>
    <div>
      <div class="tools">
        <details name="guides" class="compact"><summary>All guides</summary><nav aria-label="Guides">${menu}</nav></details>
        <details name="guides" class="outline"><summary>On this page</summary><nav aria-label="On this page">${contents}</nav></details>
      </div>
      <article id="main" tabindex="-1">
        <div class="lead">
          ${marked.parser(page.tokens.slice(0, first))}
          <button id="handoff" hidden aria-live="polite">Copy for agent</button>
        </div>
        ${marked.parser(page.tokens.slice(first))}
        <div class="edit"><a href="/${page.file}">Markdown</a><a href="${repo}/blob/main/${page.file}">View on GitHub ↗</a></div>
      </article>
    </div>
    <nav class="contents" aria-label="On this page"><strong>On this page</strong>${contents}</nav>
  </main>`
}

const magnifier = `<svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true"><circle cx="8.5" cy="8.5" r="6"/><path d="m13 13 4.5 4.5"/></svg>`
const brand = read('brand.svg')
const github = read('github.svg')
function layout({ file, route, title, description }, body) {
  const head = `${title} · Ortam`
  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${escape(head)}</title>
  <meta name="description" content="${escape(description)}">
  <meta property="og:title" content="${escape(head)}">
  <meta property="og:description" content="${escape(description)}">
  <meta name="color-scheme" content="light dark">
  ${route ? `<link rel="canonical" href="${origin}${route}">
  <link rel="alternate" type="text/markdown" href="/${file}">` : '<meta name="robots" content="noindex">'}
  <link rel="describedby" href="/llms.txt" type="text/plain">
  <link rel="icon" href="/mark.svg">
  <link rel="preload" href="/geist.woff2" as="font" type="font/woff2" crossorigin>
  <link rel="stylesheet" href="${styles}">
  <script defer src="${script}"></script>
</head>
<body>
  <a class="skip" href="#main">Skip to content</a>
  <header><nav aria-label="Main">
    <a class="brand" aria-label="Ortam home" href="/">${brand}</a>
    <a class="version" href="${repo}/releases/tag/v${version}"><span>v${version}</span></a>
    <button id="find" aria-label="Search docs" aria-keyshortcuts="Control+k Meta+k" hidden>
      ${magnifier}
      <span>Search docs</span><kbd></kbd>
    </button>
    <a href="/docs/"${route?.startsWith('/docs/') ? ' class="selected"' : ''}>Docs</a>
    <a href="${repo}" aria-label="Ortam on GitHub">${github}</a>
  </nav></header>
  ${body}
  <footer>
    <nav aria-label="More guides">
      <a href="/docs/agents/">Python</a>
      <a href="/docs/access/">Terminal</a>
      <a href="/docs/contributing/">Contribute</a>
    </nav>
    <a href="${repo}/releases">Releases</a>
    <a href="${repo}/blob/main/LICENSE">MIT License</a>
  </footer>
  <dialog aria-label="Search docs"><form method="dialog">
    ${magnifier}
    <input autofocus type="text" inputmode="search" aria-label="Search docs" placeholder="Search docs">
    <button type="button">Close</button></form><section aria-label="Search results"></section>
  </dialog>
</body>
</html>`
}

rmSync('dist', { recursive: true, force: true })
const styles = asset('style.css')
const script = asset('site.js')
for (const page of book.values()) {
  headers.push(`${page.route}\n  Link: </${page.file}>; rel="alternate"; type="text/markdown", </llms.txt>; rel="describedby"`)
  const body = page.route === '/' ? home(page) : guide(page)
  output(page.route + 'index.html', layout(page, body))
  output(page.file, page.source)
}
output('404.html', layout({ title: 'Page not found', description: 'Find the Ortam documentation.' },
  '<main id="main" class="home"><h1>Page not found</h1><p><a href="/docs/">Browse the guides</a> or <a href="/">return home</a>.</p></main>'))
const agentIndex = [`# Ortam v${version}`, '', '> ' + index.description, '', '## Guides', '']
for (const { label, href } of [{ href: '/', label: 'Ortam' }, ...navigation]) {
  if (!href) {
    agentIndex.push('', '## ' + label, '')
    continue
  }
  const page = [...book.values()].find(p => p.route === href)
  search.push(...page.sections)
  agentIndex.push(`- [${label}](${origin}/${page.file}): ${page.description}`)
}
output('llms.txt', agentIndex.join('\n') + '\n')
output('robots.txt', `Sitemap: ${origin}/sitemap.xml\n`)
output('search.json', JSON.stringify(search))
output('sitemap.xml', `<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">${[...book.values()].map(p => `<url><loc>${origin}${p.route}</loc></url>`).join('')}</urlset>`)
for (const file of files) output(file.replace(/^\.\.\//, ''), readFileSync(file))
for (const family of ['geist', 'geist-mono']) {
  const dir = `node_modules/@fontsource-variable/${family}`
  const file = `${family}.woff2`
  copyFileSync(`${dir}/files/${family}-latin-wght-normal.woff2`, `dist/${file}`)
  headers.push(`/${file}\n  Cache-Control: public, max-age=604800`)
  copyFileSync(`${dir}/LICENSE`, `dist/${family}-license.txt`)
}
output('_headers', headers.join('\n') + '\n')
console.log(`Built ${book.size} pages from Markdown`)
