// The page of projects/booking/Page.skyview, compiled, on the port of booking for Node.js.
import '../../../../../projects/booking/skelpy.css'
import '../../../../../compare/pages/says.css'
import { orders } from '../../../../../compare/pages/programs.js'
import Page from '../../../out/booking/Page.js'
import { FORGOTTEN, Money, Tag } from '../../../runtime/kinds.js'
import { id, page, rows } from '../host.js'

const slots = rows((slot) => ({ id: id(slot.id), label: slot.label, seats_left: slot.seats_left }))
const bookings = rows((one) => ({ id: id(one.id), name: one.name ?? FORGOTTEN, party: one.party, state: new Tag(one.state) }))

page({
  screenOf: () => Page,
  orders: orders.booking,
  given: {
    quoted: (cents) => ({ quoted: new Money(cents, 'EUR') }),
    open_slots: (list) => ({ open_slots: slots(list) }),
    mine: (list) => ({ mine: bookings(list) }),
  },
})
