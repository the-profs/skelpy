// The page of projects/courses/Home.skyview, compiled, on the port of courses for Node.js.
import '../../../../../projects/courses/skelpy.css'
import '../../../../../compare/pages/says.css'
import { orders } from '../../../../../compare/pages/programs.js'
import Home from '../../../out/courses/Home.js'
import { FORGOTTEN, Some, Tag } from '../../../runtime/kinds.js'
import { id, page, rows } from '../host.js'

const maybe = (value) => (value === null ? null : new Some(value))
const courses = rows((one) => ({ id: id(one.id), title: one.title }))
const seats = rows((one) => ({ id: id(one.id), title: maybe(one.title), left: one.left }))
const place = (one) => ({ id: id(one.id), turn: one.turn, name: one.name ?? FORGOTTEN, state: new Tag(one.state), mark: maybe(one.mark) })
const [mine, taught] = [rows(place), rows(place)]

page({
  screenOf: () => Home,
  orders: orders.courses,
  given: {
    caller: (person) => ({ caller: id(person) }),
    all_courses: (list) => ({ 'catalog.all_courses': courses(list) }),
    seats_left: (list) => ({ seats_left: seats(list) }),
    mine: (list) => ({ 'enrolments.mine': mine(list) }),
    my_class: (list) => ({ 'enrolments.my_class': taught(list) }),
  },
})
