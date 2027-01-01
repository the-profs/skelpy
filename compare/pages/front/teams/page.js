// The pages of projects/teams, as Skelpy compiles them, on the port of teams: a person's companies, and the projects
// of the company the address names.
import * as Projects from 'built/screens/Projects.js'
import * as Start from 'built/screens/Start.js'
import '../../../../projects/teams/teams.css'
import '../../says.css'
import { orders, teams } from '../../programs.js'
import { held, rows, some } from '../window.js'

const [companies, here, projects] = [rows({ company_name: some }), rows(), rows()]

held({
  orders: orders.teams,
  ...teams,
  screen: (within) => (within ? Projects : Start),
  // How many rows a flow has is a value of its own to a screen, which the server counts.
  shows: (page, within) =>
    within
      ? { here: here(page.here), all_projects: projects(page.all_projects), 'mine#Projects.1': page.members }
      : { caller: page.caller, mine: companies(page.mine), 'mine#Start.1': page.mine.length },
  // A company that was made is where its person goes.
  done: (effect, gave, go) => effect === 'open_company' && void go(gave),
})
