// The page of projects/courses/Home.skyview, in React.
import { useState } from 'react'
import { createRoot } from 'react-dom/client'
import '../../../../projects/courses/skelpy.css'
import '../../says.css'
import { sentence } from '../../live.js'
import { kept, orders } from '../../programs.js'
import { live } from '../live.js'

const { call, say, usePage, useSaid } = live({ orders: orders.courses })

// What the server answers a call is said to the person when it refused it.
const asked = async (answer) => say(sentence(await answer))

function Course({ course, enrol }) {
  return (
    <div className="sky-contents">
      <div className="sky-row" style={{ '--gap': '8px' }}>
        <p>{course.title}</p>
        <button type="button" onClick={() => enrol(course.id)}>
          enrol
        </button>
      </div>
    </div>
  )
}

function Seats({ count }) {
  return (
    <div className="sky-contents">
      <p>{count.title === null ? `${count.left} seats left` : `${count.title}: ${count.left} seats left`}</p>
    </div>
  )
}

function Mine({ place }) {
  return (
    <div className="sky-contents">
      <div className="sky-row" style={{ '--gap': '8px' }}>
        <p>
          {kept(place.name)}: {place.state}
        </p>
        {place.mark !== null && (
          <div className="sky-contents">
            <p>mark {place.mark}</p>
          </div>
        )}
        <button type="button" onClick={() => asked(call('withdraw', place.id))}>
          withdraw
        </button>
      </div>
    </div>
  )
}

function Student({ place }) {
  return (
    <div className="sky-contents">
      <div className="sky-row" style={{ '--gap': '8px' }}>
        <p>
          {place.turn}. {kept(place.name)}: {place.state}
        </p>
        {place.mark !== null && (
          <div className="sky-contents">
            <p>marked {place.mark}</p>
          </div>
        )}
        <button type="button" onClick={() => asked(call('mark', place.id, 8))}>
          give 8
        </button>
      </div>
    </div>
  )
}

function Page() {
  const page = usePage()
  const [name, setName] = useState('')
  const says = useSaid()
  if (!page) return null
  const enrol = (course) => asked(call('enrol', course, name))
  return (
    <>
      <main className="sky-page">
        <div className="sky-column" style={{ '--gap': '12px' }}>
          <p>Courses</p>
          <p>Your number: {page.caller}</p>
          <label className="sky-field">
            <span className="sky-label">Your name</span>
            <input value={name} onChange={(event) => setName(event.target.value)} placeholder="Name" />
          </label>
          {page.all_courses.map((course) => (
            <Course key={course.id} course={course} enrol={enrol} />
          ))}
          {page.seats_left.map((count) => (
            <Seats key={count.id} count={count} />
          ))}
          <p>Mine</p>
          {page.mine.map((place) => (
            <Mine key={place.id} place={place} />
          ))}
          <button type="button" onClick={() => asked(call('forget_me'))}>
            forget me
          </button>
          <p>My class</p>
          {page.my_class.map((place) => (
            <Student key={place.id} place={place} />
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
