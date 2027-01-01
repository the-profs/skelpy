// The page of examples/signup/Page.skyview, compiled, on its own Skelpy server: a screen with a pure that asks a text
// what it contains, and an event with a condition.
import '../../../../../examples/signup/skelpy.css'
import Page from '../../../out/signup/Page.js'
import { live } from '../../../runtime/connection.js'

live(document.getElementById('app'), document.getElementById('says'), { Page })
