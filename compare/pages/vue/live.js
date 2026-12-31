// The page a port sends, held as Vue watches it: one page, changed where it changed, so only what reads the value
// that changed is drawn again.
import { reactive } from 'vue'
import { connect, take } from '../live.js'

export function live({ orders, place, address }) {
  // Nothing is drawn until the screen comes; `says` is what the page says over itself to its person.
  const held = reactive({ page: null, says: '' })
  const socket = connect({
    place,
    address,
    hush: () => {
      held.says = ''
    },
    screen: (whole, within) => {
      held.page = { ...whole, in: within }
    },
    patch: (changes) => take(held.page, changes, orders),
  })
  return { ...socket, held }
}
