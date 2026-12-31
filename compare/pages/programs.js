// What the three pages of a program share that is the program's and not the framework's: the order of each list it
// shows, and, of a program of several screens, the address of each.

// A list by a field of its rows and then by their ids, as a flow that says `sort` keeps it. A text is compared by its
// UTF-16 units, which is the order of its characters for all but those beyond the basic plane.
const by = (field) => (a, b) => (a[field] < b[field] ? -1 : a[field] > b[field] ? 1 : a.id < b.id ? -1 : 1)

// A list with no order here is in the order its rows came, which is the order the server keeps it in.
export const orders = {
  booking: { open_slots: by('label') },
  // A person's companies are in the order of their ids, as a flow that says no `sort` keeps them.
  teams: { mine: (a, b) => (a.id < b.id ? -1 : 1), all_projects: by('title') },
  courses: { all_courses: by('title'), my_class: by('turn') },
}

// A value of a person, which is gone when they asked to be forgotten: a page says so, in the word a Skelpy page says.
export const kept = (value) => value ?? 'forgotten'

// The screens of teams: a person's companies at `/`, and the projects of a company at `/<company>/Projects`.
const projects = /^\/([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})\/Projects$/
export const teams = {
  // The company the address names: none at a person's companies.
  place: () => projects.exec(location.pathname)?.[1] ?? null,
  address: (company) => (company ? `/${company}/Projects` : '/'),
}
