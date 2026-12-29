// A key that copies the line beside it, and says so.
for (const key of document.querySelectorAll('[data-copy]')) {
  key.addEventListener('click', async () => {
    await navigator.clipboard.writeText(key.previousElementSibling.textContent)
    key.textContent = 'Copied'
    setTimeout(() => (key.textContent = 'Copy'), 1600)
  })
}

// A choice among a few: the key pressed shows what it names, and the others wait their turn.
for (const root of document.querySelectorAll('[data-pick]')) {
  const keys = [...root.querySelectorAll('[data-key]')]
  const show = (key) => {
    for (const one of keys) one.setAttribute('aria-pressed', one.dataset.key === key)
    for (const pane of root.querySelectorAll('[data-for]')) pane.hidden = pane.dataset.for !== key
  }
  for (const one of keys) one.addEventListener('click', () => show(one.dataset.key))
  show(keys[0].dataset.key)
}

// A page draws one line, once, when it is first seen: the dimension string its figure stands on.
for (const line of document.querySelectorAll('[data-draw]')) {
  new IntersectionObserver(([seen], watch) => {
    if (!seen.isIntersecting) return
    line.classList.add('seen')
    watch.disconnect()
  }, { rootMargin: '0px 0px -12% 0px' }).observe(line)
}
