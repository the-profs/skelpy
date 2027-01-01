// The page of projects/booking/Page.skyview, compiled, on its own Skelpy server.
import '../../../../../projects/booking/skelpy.css'
import '../../../../../compare/pages/says.css'
import Page from '../../../out/booking/Page.js'
import { live } from '../../../runtime/connection.js'

live(document.getElementById('app'), document.getElementById('says'), { Page })
