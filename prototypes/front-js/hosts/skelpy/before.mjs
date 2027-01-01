// What stands before a Skelpy server so that a compiled page is the page of its origin, which is what a build that
// wrote compiled screens would serve itself: the files of the compiled page are served here, as a port on Node.js
// serves a framework's (compare/pages/serve.mjs), and the socket of a window is passed on to the server behind, byte
// for byte. A page is asked of the server behind too, for the cookie it gives a device, and the compiled one is sent.
//
//   PORT=<port> BEHIND=<port of the Skelpy server> PAGES=<the built page> node before.mjs
import http from 'node:http'
import net from 'node:net'
import path from 'node:path'
import { served } from '../../../../compare/pages/serve.mjs'

const { PORT, BEHIND, PAGES } = process.env
if (!PORT || !BEHIND || !PAGES) throw new Error('PORT, BEHIND, the port of the Skelpy server, and PAGES, the built page')
const files = served(PAGES)
// A device that has its cookie is given none by what serves the files: the cookie is the Skelpy server's to give.
const known = `device=${'0'.repeat(32)}`

const server = http.createServer(async (request, response) => {
  if (path.extname(new URL(request.url, 'http://before').pathname)) return files(request, response)
  try {
    const behind = await fetch(`http://127.0.0.1:${BEHIND}${request.url}`, { headers: { cookie: request.headers.cookie ?? '' }, redirect: 'manual' })
    await behind.arrayBuffer()
    const cookies = behind.headers.getSetCookie()
    if (cookies.length) response.setHeader('set-cookie', cookies)
  } catch {
    return response.writeHead(502).end()
  }
  files(Object.create(request, { headers: { value: { ...request.headers, cookie: known } } }), response)
})

server.on('upgrade', (request, socket, head) => {
  const behind = net.connect(Number(BEHIND), '127.0.0.1')
  const gone = () => {
    socket.destroy()
    behind.destroy()
  }
  socket.on('error', gone)
  behind.on('error', gone)
  socket.setNoDelay(true)
  behind.setNoDelay(true)
  behind.on('connect', () => {
    let said = `${request.method} ${request.url} HTTP/1.1\r\n`
    for (let at = 0; at < request.rawHeaders.length; at += 2) said += `${request.rawHeaders[at]}: ${request.rawHeaders[at + 1]}\r\n`
    behind.write(`${said}\r\n`)
    if (head.length) behind.write(head)
    socket.pipe(behind).pipe(socket)
  })
})

server.listen(Number(PORT), '127.0.0.1')
