// The pages of projects/teams, Start.skyview and Projects.skyview, in React.
import { useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import '../../../../projects/teams/teams.css'
import '../../says.css'
import { arrived, once, sentence } from '../../live.js'
import { orders, teams } from '../../programs.js'
import { live } from '../live.js'

const { call, go, say, usePage, useSaid } = live({ orders: orders.teams, ...teams })

// The call of a form of a screen, sent once at a time for as long as the screen is there.
const useOnce = (send) => useState(() => once(send))[0]

// The tab is named by the heading of the screen, or by the program while it has none.
function useTitle(heading) {
  useEffect(() => {
    document.title = heading || 'teams'
  }, [heading])
}

// A form sends its call by its button, and nothing by Enter.
const stay = (event) => event.preventDefault()

function Start({ page }) {
  const [name, setName] = useState('')
  const opens = useOnce((named) => call('open_company', named))
  useTitle('Your companies')
  // A company that was made is where its person goes, and the form is as it was.
  const make = async () => {
    const answer = await opens(name)
    if (!answer) return
    say(sentence(answer))
    if (answer.ok === undefined) return
    setName('')
    go(answer.ok)
  }
  return (
    <main className="page">
      <h1>Your companies</h1>
      <p className="number">
        Your number: <code>{page.caller}</code>
      </p>
      <ul className="list" role="list">
        {page.mine.map((member) => (
          <li key={member.id}>
            <span>{member.company_name ?? 'A new company'}</span>
            <button type="button" onClick={() => go(member.company)}>
              open
            </button>
          </li>
        ))}
      </ul>
      {page.mine.length === 0 && <p>You are in no company yet.</p>}
      <form className="row" onSubmit={stay}>
        <label>
          New company <input value={name} onChange={(event) => setName(event.target.value)} />
        </label>
        <button type="button" onClick={make}>
          make
        </button>
      </form>
    </main>
  )
}

function Project({ project }) {
  return (
    <li>
      <span>{project.title}</span>
      {project.done ? (
        <span className="done">done</span>
      ) : (
        <button type="button" onClick={async () => say(sentence(await call('finish', project.id)))}>
          finish
        </button>
      )}
    </li>
  )
}

function Projects({ page }) {
  const [title, setTitle] = useState('')
  const [number, setNumber] = useState('')
  // Why the last person was not added, which the page says where its template reads it.
  const [refused, setRefused] = useState('')
  const adds = useOnce((titled) => call('add_project', titled))
  const joins = useOnce((person) => call('add_member', person))
  useTitle(page.here[0]?.name)
  const add = async () => {
    const answer = await adds(title)
    if (!answer) return
    say(sentence(answer))
    if (answer.ok !== undefined) setTitle('')
  }
  const join = async () => {
    const answer = await joins(number)
    if (!answer) return
    setRefused(answer.reject ?? '')
    say(answer.reject === undefined ? sentence(answer) : '')
    if (answer.ok !== undefined) setNumber('')
  }
  return (
    <main className="page">
      <button type="button" className="back" onClick={() => go(null)}>
        your companies
      </button>
      {page.here.map((company) => (
        <h1 key={company.id}>{company.name}</h1>
      ))}
      <ul className="list" role="list">
        {page.all_projects.map((project) => (
          <Project key={project.id} project={project} />
        ))}
      </ul>
      <form className="row" onSubmit={stay}>
        <label>
          New project <input value={title} onChange={(event) => setTitle(event.target.value)} />
        </label>
        <button type="button" onClick={add}>
          add
        </button>
      </form>
      <p>{page.members} members</p>
      <form className="row" onSubmit={stay}>
        <label>
          Number of a person <input value={number} onChange={(event) => setNumber(event.target.value)} />
        </label>
        <button type="button" onClick={join}>
          add member
        </button>
      </form>
      {refused && <p className="refused">{refused}</p>}
    </main>
  )
}

function Page() {
  const page = usePage()
  const says = useSaid()
  // The page starts at its heading when it comes to another screen, and not when it loads.
  const within = page?.in
  const loaded = useRef(false)
  useEffect(() => {
    if (within === undefined) return
    if (loaded.current) arrived()
    loaded.current = true
  }, [within])
  if (!page) return null
  return (
    <>
      {page.in ? <Projects key={page.in} page={page} /> : <Start page={page} />}
      <p id="says" role="alert" onClick={() => say('')}>
        {says}
      </p>
    </>
  )
}

createRoot(document.getElementById('app')).render(<Page />)
