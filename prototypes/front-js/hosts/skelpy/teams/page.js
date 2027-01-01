// The pages of projects/teams, compiled, on their own Skelpy server.
import '../../../../../projects/teams/teams.css'
import '../../../../../compare/pages/says.css'
import Projects from '../../../out/teams/Projects.js'
import Start from '../../../out/teams/Start.js'
import { live } from '../../../runtime/connection.js'

live(document.getElementById('app'), document.getElementById('says'), { Start, Projects })
