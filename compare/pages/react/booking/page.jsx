// The page of projects/booking/Page.skyview, in React.
import { useState } from 'react'
import { createRoot } from 'react-dom/client'
import '../../../../projects/booking/skelpy.css'
import '../../says.css'
import { sentence } from '../../live.js'
import { kept, orders } from '../../programs.js'
import { live } from '../live.js'

const { call, say, usePage, useSaid } = live({ orders: orders.booking })

const money = (cents) => `EUR ${(cents / 100).toFixed(2)}`

// What the server answers a call is said to the person when it refused it.
const asked = async (answer) => say(sentence(await answer))

function Slot({ slot, book }) {
  return (
    <div className="sky-contents">
      <div className="sky-row" style={{ '--gap': '8px' }}>
        <p>
          {slot.label}: {slot.seats_left} seats
        </p>
        <button type="button" onClick={() => book(slot.id)}>
          book
        </button>
      </div>
    </div>
  )
}

function Mine({ booking }) {
  return (
    <div className="sky-contents">
      <div className="sky-column" style={{ '--gap': '8px' }}>
        <p>
          {kept(booking.name)}: {booking.party} guests, {booking.state}
        </p>
        <div className="sky-row" style={{ '--gap': '8px' }}>
          <button type="button" onClick={() => asked(call('cancel'))}>
            cancel
          </button>
          <button type="button" onClick={() => asked(call('forget_me'))}>
            forget me
          </button>
        </div>
      </div>
    </div>
  )
}

function Page() {
  const page = usePage()
  const [party, setParty] = useState(2)
  const [name, setName] = useState('')
  const [phone, setPhone] = useState('')
  const says = useSaid()
  if (!page) return null
  const book = (slot) => asked(call('request', slot, party, name, phone))
  return (
    <>
      <main className="sky-page">
        <div className="sky-column" style={{ '--gap': '12px' }}>
          <p>Tonight</p>
          <p>deposit {money(page.quoted)}</p>
          {page.open_slots.map((slot) => (
            <Slot key={slot.id} slot={slot} book={book} />
          ))}
          <div className="sky-row" style={{ '--gap': '8px' }}>
            <button type="button" onClick={() => setParty(party - 1)}>
              fewer
            </button>
            <p>{party} guests</p>
            <button type="button" onClick={() => setParty(party + 1)}>
              more
            </button>
          </div>
          <label className="sky-field">
            <span className="sky-label">Name</span>
            <input value={name} onChange={(event) => setName(event.target.value)} placeholder="Your name" />
          </label>
          <label className="sky-field">
            <span className="sky-label">Phone</span>
            <input value={phone} onChange={(event) => setPhone(event.target.value)} placeholder="Your phone" />
          </label>
          {page.mine.map((booking) => (
            <Mine key={booking.id} booking={booking} />
          ))}
        </div>
      </main>
      <p id="says" role="alert" onClick={() => say('')}>
        {says}
      </p>
    </>
  )
}

createRoot(document.getElementById('app')).render(<Page />)
