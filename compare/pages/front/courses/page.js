// The page of projects/courses/Home.skyview, as Skelpy compiles it, on the port of courses. The screen reads what
// the modules of the program show by their names there.
import * as Home from 'built/screens/Home.js'
import '../../../../projects/courses/skelpy.css'
import '../../says.css'
import { orders } from '../../programs.js'
import { forgotten, held, rows, some } from '../window.js'

const placed = { name: forgotten, mark: some }
const [courses, seats, mine, taught] = [rows(), rows({ title: some }), rows(placed), rows(placed)]

held({
  orders: orders.courses,
  screen: () => Home,
  shows: (page) => ({
    caller: page.caller,
    'catalog.all_courses': courses(page.all_courses),
    seats_left: seats(page.seats_left),
    'enrolments.mine': mine(page.mine),
    'enrolments.my_class': taught(page.my_class),
  }),
})
