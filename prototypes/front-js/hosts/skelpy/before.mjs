// What stands before a Skelpy server so that a compiled page is the page of its origin, which is what a build that
// wrote compiled screens would serve itself: the files of the compiled page are served here, as a port on Node.js
// serves a framework's (compare/pages/serve.mjs), and the socket of a window is passed on to the server behind, byte
// for byte. A page is asked of the server behind too, for the cookie it gives a device, and the compiled one is sent.
//
//
//   PORT=<port> BEHIND=<port of the Skelpy server> PAGES=<the built page> [LEAN=1] node before.mjs
//
// With LEAN, the screen a window is sent whole is sent without its nodes and its pures, which a compiled page does not
// read: what a Skelpy server would leave out itself for a window that says its screens are compiled. The server is
// not changed for the prototype, so it is done here, to the frames on their way.
import http from 'node:http'
import net from 'node:net'
import path from 'node:path'
import { served } from '../../../../compare/pages/serve.mjs'
import { decode, encode } from '../../runtime/codec.js'

const { PORT, BEHIND, PAGES, LEAN } = process.env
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
    socket.pipe(behind)
    if (LEAN) lean(behind, socket)
    else behind.pipe(socket)
  })
})

// A binary frame of a server, which are whole and not masked: the same, or, of a screen sent whole, without what a
// compiled page does not read.
function without(frame, head) {
  const said = decode(frame.subarray(head))
  if (said.k !== 'snap') return frame
  delete said.ui
  delete said.pures
  const body = Buffer.from(encode(said))
  const start = body.length < 126 ? Buffer.from([0x82, body.length]) : Buffer.alloc(4)
  if (body.length >= 126) {
    if (body.length > 65535) return frame
    start[0] = 0x82
    start[1] = 126
    start.writeUInt16BE(body.length, 2)
  }
  return Buffer.concat([start, body])
}

// What the server behind sends, passed on frame by frame.
function lean(behind, socket) {
  let held = Buffer.alloc(0)
  let greeted = false
  behind.on('data', (chunk) => {
    held = held.length ? Buffer.concat([held, chunk]) : chunk
    if (!greeted) {
      const end = held.indexOf('\r\n\r\n')
      if (end < 0) return
      socket.write(held.subarray(0, end + 4))
      held = held.subarray(end + 4)
      greeted = true
    }
    for (;;) {
      if (held.length < 2) return
      let size = held[1] & 127
      let head = 2
      if (size === 126) {
        if (held.length < 4) return
        size = held.readUInt16BE(2)
        head = 4
      } else if (size === 127) {
        if (held.length < 10) return
        size = Number(held.readBigUInt64BE(2))
        head = 10
      }
      if (held.length < head + size) return
      const frame = held.subarray(0, head + size)
      held = held.subarray(head + size)
      socket.write(frame[0] === 0x82 ? without(frame, head) : frame)
    }
  })
  behind.on('end', () => socket.end())
}

server.listen(Number(PORT), '127.0.0.1')
