// The page of projects/courses/Home.skyview, compiled, on its own Skelpy server.
import '../../../../../projects/courses/skelpy.css'
import '../../../../../compare/pages/says.css'
import Home from '../../../out/courses/Home.js'
import { live } from '../../../runtime/connection.js'

live(document.getElementById('app'), document.getElementById('says'), { Home })
