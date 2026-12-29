// What moves on the site of Skelpy. Every page reads without it.
const still = matchMedia('(prefers-reduced-motion: reduce)').matches

// Things arrive as the page is read.
const seen = new IntersectionObserver(
  (entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue
      entry.target.classList.add('in')
      seen.unobserve(entry.target)
      const count = entry.target.querySelector('[data-count]')
      if (count) climb(count)
    }
  },
  { rootMargin: '0px 0px -8% 0px', threshold: 0.12 },
)
for (const one of document.querySelectorAll('.reveal, .gone, .term, .meter')) seen.observe(one)

// A number climbs to what it says.
function climb(node) {
  const end = Number(node.dataset.count)
  if (still || !end) return
  const start = performance.now()
  const step = (now) => {
    const at = Math.min(1, (now - start) / 1400)
    node.textContent = Math.round(end * (1 - (1 - at) ** 4)).toLocaleString('en')
    if (at < 1) requestAnimationFrame(step)
  }
  requestAnimationFrame(step)
}

// The first heading arrives a word at a time.
for (const heading of document.querySelectorAll('.hero h1')) {
  let count = 0
  const split = (node) => {
    for (const child of [...node.childNodes]) {
      if (child.nodeType === 3) {
        const parts = child.textContent.split(/(\s+)/).filter(Boolean)
        child.replaceWith(...parts.map((part) => {
          if (!part.trim()) return part
          const word = document.createElement('span')
          word.className = 'w'
          word.style.setProperty('--w', count++)
          word.textContent = part
          return word
        }))
      } else if (child.nodeType === 1 && !child.classList.contains('eyebrow')) split(child)
    }
  }
  split(heading)
}

// The sheet behind the first screen is lit where the pointer is.
for (const hero of document.querySelectorAll('.hero')) {
  const sheet = hero.querySelector('.sky')
  if (sheet) hero.addEventListener('pointermove', (event) => {
    const box = hero.getBoundingClientRect()
    sheet.style.setProperty('--px', `${event.clientX - box.left}px`)
    sheet.style.setProperty('--py', `${event.clientY - box.top}px`)
  })
}

// A button leans towards the pointer.
if (!still && matchMedia('(hover: hover)').matches) {
  for (const button of document.querySelectorAll('.btn:not(.small)')) {
    button.addEventListener('pointermove', (event) => {
      const box = button.getBoundingClientRect()
      button.style.transform = `translate(${(event.clientX - box.left - box.width / 2) * 0.18}px, ${(event.clientY - box.top - box.height / 2) * 0.3}px)`
    })
    button.addEventListener('pointerleave', () => (button.style.transform = ''))
  }
}

// A scene holds still while the page is read through it: how far through, from 0 to 1, moves what is on its stage.
// A path is read as it goes by, not held: 0 when its top is three quarters down the window, 1 when its end is.
const scenes = [...document.querySelectorAll('.scene')], paths = [...document.querySelectorAll('[data-track]')]
const within = (value) => Math.min(1, Math.max(0, value))
if (scenes.length || paths.length) {
  const place = () => {
    for (const scene of scenes) {
      const box = scene.getBoundingClientRect(), p = within(-box.top / (box.height - innerHeight))
      scene.style.setProperty('--p', p.toFixed(4))
      // A number that a scene counts from one value to another, between two points of its length.
      for (const tally of scene.querySelectorAll('[data-tally]')) {
        const [from, to, start, end] = tally.dataset.tally.split(',').map(Number)
        tally.textContent = Math.round(from + (to - from) * within((p - start) / (end - start)))
      }
    }
    for (const path of paths) {
      const box = path.getBoundingClientRect()
      path.style.setProperty('--p', within((innerHeight * 0.72 - box.top) / box.height).toFixed(4))
    }
  }
  addEventListener('scroll', place, { passive: true })
  addEventListener('resize', place)
  place()
}

// A choice among a few: the one pressed shows its pane, and the others wait their turn.
for (const root of document.querySelectorAll('[data-pick]')) {
  const keys = [...root.querySelectorAll('[data-key]')]
  const show = (key) => {
    for (const one of keys) one.setAttribute('aria-pressed', one.dataset.key === key)
    for (const pane of root.querySelectorAll('[data-for]')) pane.hidden = pane.dataset.for !== key
    for (const part of root.querySelectorAll('[data-layer]')) part.classList.toggle('on', part.dataset.layer === key)
    root.dataset.on = key
  }
  for (const one of keys) one.addEventListener('click', () => show(one.dataset.key))
  show(keys[0].dataset.key)
}

// A log of a few events, read up to the line the handle is on: what was held then. Seen for the first time, it plays itself once.
for (const root of document.querySelectorAll('[data-replay]')) {
  const events = [...root.querySelectorAll('[data-set]')], handle = root.querySelector('input'), when = root.querySelector('output')
  const read = () => {
    const at = +handle.value, held = {}
    events.forEach((event, i) => {
      event.classList.toggle('on', i < at)
      event.classList.toggle('last', i === at - 1)
      const [key, value] = event.dataset.set.split('=')
      if (i < at) held[key] = +value
    })
    for (const box of root.querySelectorAll('[data-key]')) {
      const value = held[box.dataset.key]
      box.style.setProperty('--v', value ?? 0)
      box.lastElementChild.textContent = value ?? 'not yet'
      box.classList.toggle('none', value === undefined)
    }
    when.textContent = at ? events[at - 1].querySelector('time').textContent : 'the start'
  }
  let touched = matchMedia('(prefers-reduced-motion: reduce)').matches
  const go = (to) => { touched = true; handle.value = to; read() }
  handle.addEventListener('input', () => go(handle.value))
  events.forEach((event, i) => event.addEventListener('click', () => go(i + 1)))
  read()
  new IntersectionObserver(([seen], watch) => {
    if (!seen.isIntersecting) return
    watch.disconnect()
    let at = 0
    const play = () => { if (touched || at > events.length) return; handle.value = at++; read(); setTimeout(play, 520) }
    play()
  }, { threshold: 0.6 }).observe(root)
}

// One number that a few drawings of a client share: a press on any of them is seen on all.
for (const root of document.querySelectorAll('[data-shared]')) {
  const faces = [...root.querySelectorAll('[data-n]')]
  let n = +faces[0].textContent
  for (const button of root.querySelectorAll('[data-bump]')) button.addEventListener('click', () => {
    n = Math.max(0, n + +button.dataset.bump)
    for (const face of faces) { face.textContent = n; face.classList.remove('tick'); void face.offsetWidth; face.classList.add('tick') }
  })
}

// A press that is shown on the drawing it names, and taken back by the next press.
for (const button of document.querySelectorAll('[data-flip]')) button.addEventListener('click', () => {
  button.textContent = document.getElementById(button.dataset.flip).classList.toggle('gone') ? button.dataset.back : button.dataset.go
})

// A card lights where the pointer is.
for (const card of document.querySelectorAll('.card')) {
  card.addEventListener('pointermove', (event) => {
    const box = card.getBoundingClientRect()
    card.style.setProperty('--mx', `${event.clientX - box.left}px`)
    card.style.setProperty('--my', `${event.clientY - box.top}px`)
  })
}

// A command is copied by its button.
for (const button of document.querySelectorAll('.copy')) {
  button.addEventListener('click', async () => {
    await navigator.clipboard.writeText(button.previousElementSibling.textContent)
    button.classList.add('done')
    button.textContent = 'Copied'
    setTimeout(() => {
      button.classList.remove('done')
      button.textContent = 'Copy'
    }, 1600)
  })
}

// Two windows and one value, drawn by this page as a picture of what `skelpy dev` does: a window buys, the server
// commits, and the other window is sent the change with its cause.
const demo = document.querySelector('.demo')
if (demo) {
  const wins = [...demo.querySelectorAll('.win')]
  const wire = demo.querySelector('.wire')
  const server = demo.querySelector('.srv')
  const log = demo.querySelector('.log')
  let stock = 5
  let busy = false
  let touched = 0

  const show = (node, value) => {
    const number = node.querySelector('.n')
    number.textContent = value
    number.classList.remove('bump')
    void number.offsetWidth
    number.classList.add('bump')
  }
  const flash = (node) => {
    node.classList.add('flash')
    setTimeout(() => node.classList.remove('flash'), 600)
  }

  function buy(from) {
    if (busy) return
    busy = true
    const before = stock
    const full = stock === 0
    stock = full ? 5 : stock - 1
    const call = full ? 'restock' : 'buy'
    const other = wins[1 - from]
    show(wins[from], stock)
    wire.className = `wire ${from === 0 ? 'ab' : 'ba'}`
    setTimeout(() => {
      show(server, stock)
      flash(server)
    }, 270)
    setTimeout(() => {
      show(other, stock)
      flash(other)
      log.innerHTML = `window ${'AB'[1 - from]} was sent: <b>${call}, called by another person: stock ${before} -&gt; ${stock}</b>`
      for (const win of wins) win.querySelector('button').textContent = stock === 0 ? 'restock' : 'buy'
    }, 560)
    setTimeout(() => {
      wire.className = 'wire'
      busy = false
    }, 700)
  }

  wins.forEach((win, index) =>
    win.querySelector('button').addEventListener('click', () => {
      touched = Date.now()
      buy(index)
    }),
  )

  // While nobody tries it, the windows take turns, only while they are on the screen.
  let turn = 0
  let timer
  new IntersectionObserver(([entry]) => {
    clearInterval(timer)
    if (!entry.isIntersecting || still) return
    timer = setInterval(() => {
      if (Date.now() - touched < 9000) return
      buy(turn++ % 2)
    }, 2400)
  }).observe(demo)
}
