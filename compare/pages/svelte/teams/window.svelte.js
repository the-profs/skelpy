// The window of the page, which its screens share: its socket, what it holds of the page, and what it says to its
// person over the page.
import { orders, teams } from '../../programs.js'
import { live } from '../live.svelte.js'

export const { call, go, held } = live({ orders: orders.teams, ...teams })
