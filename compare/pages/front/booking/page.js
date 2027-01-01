// The page of projects/booking/Page.skyview, as Skelpy compiles it, on the port of booking.
import { Money } from 'built/front.js'
import * as Page from 'built/screens/Page.js'
import '../../../../projects/booking/skelpy.css'
import '../../says.css'
import { orders } from '../../programs.js'
import { forgotten, held, made, rows } from '../window.js'

// The deposit is an amount, which the port says in cents.
const quoted = made((cents) => new Money(cents, 'EUR'))
const [slots, mine] = [rows(), rows({ name: forgotten })]

held({
  orders: orders.booking,
  screen: () => Page,
  shows: (page) => ({ quoted: quoted(page.quoted), open_slots: slots(page.open_slots), mine: mine(page.mine) }),
})
