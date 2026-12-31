// The page a port sends, held as React reads it: made anew at each change, with each row that did not change kept,
// so a row drawn by a component that is remembered is drawn again only when it changed.
import { useSyncExternalStore } from 'react'
import { connect, taken } from '../live.js'

export function live({ orders, place, address }) {
  // Nothing is drawn until the screen comes.
  let page = null
  // What the page says over itself to its person.
  let said = ''
  const drawn = new Set()
  const draw = () => drawn.forEach((one) => one())
  const say = (text) => {
    if (text === said) return
    said = text
    draw()
  }
  const socket = connect({
    place,
    address,
    hush: () => say(''),
    screen: (whole, within) => {
      page = { ...whole, in: within }
      draw()
    },
    patch: (changes) => {
      page = taken(page, changes, orders)
      draw()
    },
  })
  const watch = (one) => {
    drawn.add(one)
    return () => drawn.delete(one)
  }
  return {
    ...socket,
    say,
    usePage: () => useSyncExternalStore(watch, () => page),
    useSaid: () => useSyncExternalStore(watch, () => said),
  }
}
