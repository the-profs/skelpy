// The page of examples/life/Board.skyview, compiled, on its own Skelpy server: a screen that reads tuples, a set, a
// range and a function, which the three programs do not.
import '../../../../../examples/life/life.css'
import Board from '../../../out/life/Board.js'
import { live } from '../../../runtime/connection.js'

live(document.getElementById('app'), document.getElementById('says'), { Board })
