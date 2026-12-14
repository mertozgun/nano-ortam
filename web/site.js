const dialog = document.querySelector('dialog')
const find = document.querySelector('#find')
const input = dialog.querySelector('input')
const results = dialog.querySelector('section')
let sections

function search() {
  const query = input.value.toLowerCase().trim()
  const words = query.split(/\s+/)
  const matches = sections.filter(({ page, heading, text, url }) => {
    if (!query) return url.startsWith('/docs/') && !url.includes('#')
    const source = (page + ' ' + heading + ' ' + text).toLowerCase()
    return words.every(word => source.includes(word))
  })
  function score({ heading, text, terms }) {
    if (terms?.includes(query)) return 4
    if (heading.toLowerCase().includes(query)) return 3
    if (text.toLowerCase().includes('\n' + query)) return 2
    return text.toLowerCase().includes(query) ? 1 : 0
  }
  if (query) matches.sort((a, b) => score(b) - score(a))
  results.replaceChildren()
  results.scrollTop = 0
  for (const { page, heading, url } of query ? matches.slice(0, 10) : matches) {
    const a = document.createElement('a')
    a.href = url
    a.textContent = heading
    if (page !== heading) {
      const parent = document.createElement('span')
      parent.textContent = url.startsWith('/#') ? 'Ortam' : page
      a.append(parent)
    }
    a.onclick = () => dialog.close()
    results.append(a)
  }
  if (!matches.length) results.textContent = 'No matching sections. Try a command like “fork”.'
}

async function openSearch() {
  dialog.showModal()
  input.value = ''
  input.focus()
  if (!sections) {
    results.textContent = 'Loading sections…'
    try {
      sections = await fetch('/search.json').then(response => response.json())
    } catch {
      results.textContent = 'Search is unavailable. Browse the guides from Docs.'
      return
    }
  }
  search()
}

const shortcut = /mac|iphone|ipad/i.test(navigator.userAgentData?.platform ?? navigator.userAgent) ? '⌘ K' : 'Ctrl K'
find.querySelector('kbd').textContent = shortcut
find.setAttribute('aria-label', 'Search docs ' + shortcut)
find.hidden = false
find.onclick = openSearch
input.oninput = () => sections && search()
dialog.onkeydown = event => {
  if (event.isComposing || !['ArrowDown', 'ArrowUp'].includes(event.key)) return
  const items = [input, ...results.children]
  const index = items.indexOf(event.target)
  if (index < 0) return
  event.preventDefault()
  items[index + (event.key === 'ArrowDown' ? 1 : -1)]?.focus()
}
dialog.querySelector('button').onclick = () => dialog.close()
dialog.querySelector('form').onsubmit = event => {
  event.preventDefault()
  results.firstElementChild?.click()
}
dialog.onclick = event => {
  if (event.target === dialog) dialog.close()
}
document.addEventListener('keydown', event => {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
    event.preventDefault()
    if (!dialog.open) openSearch()
  }
})

document.addEventListener('click', event => {
  const menu = document.querySelector('details[open]')
  if (menu && (!menu.contains(event.target) || event.target.closest('a'))) menu.open = false
})
document.addEventListener('keydown', event => {
  if (dialog.open || !['Tab', 'Escape'].includes(event.key)) return
  const menu = document.querySelector('details[open]')
  if (!menu) return
  if (event.key === 'Escape') {
    menu.open = false
    menu.querySelector('summary').focus()
  } else {
    requestAnimationFrame(() => {
      if (!menu.contains(document.activeElement)) menu.open = false
    })
  }
})

const handoff = document.querySelector('#handoff')
if (handoff && navigator.clipboard?.write && window.ClipboardItem) {
  handoff.hidden = false
  handoff.onclick = async () => {
    if (handoff.ariaDisabled === 'true') return
    handoff.ariaDisabled = 'true'
    const url = document.querySelector('link[type="text/markdown"]').href
    handoff.textContent = 'Copying…'
    try {
      const page = fetch(url).then(async response => {
        if (!response.ok || !response.headers.get('Content-Type')?.startsWith('text/markdown')) throw Error('Expected Markdown')
        return new Blob([await response.text(), '\nSource: ', url], { type: 'text/plain' })
      })
      await navigator.clipboard.write([new ClipboardItem({ 'text/plain': page })])
      handoff.textContent = 'Copied'
    } catch {
      handoff.textContent = 'Copy failed'
    }
    setTimeout(() => {
      handoff.ariaDisabled = 'false'
      handoff.textContent = 'Copy for agent'
    }, 1400)
  }
}

for (const code of document.querySelectorAll('pre code:is(.language-sh,.language-python), .tasks li code')) {
  const button = document.createElement('button')
  button.className = 'copy'
  const label = code.closest('.tasks') ? 'Copy ' + code.textContent : 'Copy code'
  button.setAttribute('aria-label', label)
  button.innerHTML = '<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" aria-hidden="true"><rect x="5" y="5" width="9" height="9" rx="1"/><path d="M3 11H2V2h9v1"/></svg>'
  button.onclick = async () => {
    if (button.ariaDisabled === 'true') return
    button.ariaDisabled = 'true'
    try {
      await navigator.clipboard.writeText(code.textContent.trimEnd())
      button.setAttribute('aria-label', 'Copied')
    } catch {
      window.getSelection().selectAllChildren(code)
      button.setAttribute('aria-label', 'Select and copy')
    }
    setTimeout(() => {
      button.ariaDisabled = 'false'
      button.setAttribute('aria-label', label)
    }, 1400)
  }
  code.before(button)
}

const outline = [...document.querySelectorAll('.contents a')]
if (outline.length) {
  const highlight = () => {
    const top = link => document.getElementById(link.hash.slice(1)).getBoundingClientRect().top
    const end = scrollY + innerHeight >= document.documentElement.scrollHeight - 1
    const active = end
      ? outline.find(link => link.hash === location.hash && top(link) >= 56) ?? (scrollY ? outline.at(-1) : outline[0])
      : outline.findLast(link => top(link) <= 114) ?? outline[0]
    for (const link of outline) link.classList.toggle('current', link === active)
  }
  document.addEventListener('scroll', highlight, { passive: true })
  window.addEventListener('hashchange', highlight)
  window.addEventListener('resize', highlight)
  highlight()
}
