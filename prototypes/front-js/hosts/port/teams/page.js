// The pages of projects/teams, compiled, on the port of teams for Node.js.
import '../../../../../projects/teams/teams.css'
import '../../../../../compare/pages/says.css'
import { orders, teams } from '../../../../../compare/pages/programs.js'
import Projects from '../../../out/teams/Projects.js'
import Start from '../../../out/teams/Start.js'
import { Some } from '../../../runtime/kinds.js'
import { id, page, rows } from '../host.js'

const members = rows((one) => ({ id: id(one.id), company: id(one.company), company_name: one.company_name === null ? null : new Some(one.company_name) }))
const companies = rows((one) => ({ id: id(one.id), name: one.name }))
const projects = rows((one) => ({ id: id(one.id), title: one.title, done: one.done }))

page({
  screenOf: (within) => (within ? Projects : Start),
  orders: orders.teams,
  ...teams,
  given: {
    caller: (hex) => ({ caller: id(hex) }),
    // A person's companies, and how many they are, which the screen reads as a count of its own.
    mine: (list) => ({ mine: members(list), 'mine#Start.1': list.length }),
    here: (list) => ({ here: companies(list) }),
    all_projects: (list) => ({ all_projects: projects(list) }),
    members: (count) => ({ 'mine#Projects.1': count }),
  },
  // A company that was made is where its person goes.
  called: (name, answer, socket) => name === 'open_company' && answer.ok !== undefined && socket.go(answer.ok),
})
