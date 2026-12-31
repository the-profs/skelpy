// What a port on Node.js serves a page with, for the screens side by side (docs/compare.md): the files a framework's
// build wrote, each compressed once as the server starts, with Brotli and with gzip, as a Skelpy server sends its own.
// The page is never kept by a cache, and a file whose name holds the hash of its bytes is kept a year. A device that
// comes without its cookie is given one, as a Skelpy server gives it. With no folder, a port serves no page.
import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'
import zlib from 'node:zlib'

const kinds = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
}

function read(folder) {
  const files = new Map()
  for (const name of fs.readdirSync(folder, { recursive: true })) {
    const file = path.join(folder, name)
    const kind = kinds[path.extname(file)]
    if (!kind || !fs.statSync(file).isFile()) continue
    const plain = fs.readFileSync(file)
    const quality = { [zlib.constants.BROTLI_PARAM_QUALITY]: 11, [zlib.constants.BROTLI_PARAM_SIZE_HINT]: plain.length }
    files.set(`/${name.split(path.sep).join('/')}`, {
      kind,
      plain,
      br: zlib.brotliCompressSync(plain, { params: quality }),
      gzip: zlib.gzipSync(plain, { level: 9 }),
    })
  }
  return files
}

// What answers the requests of a port that are not its socket.
export function served(folder) {
  if (!folder) return (_request, response) => response.writeHead(404).end()
  const files = read(folder)
  return (request, response) => {
    if (request.method !== 'GET' && request.method !== 'HEAD') {
      return response.writeHead(405, { allow: 'GET, HEAD' }).end()
    }
    const asked = new URL(request.url, 'http://port').pathname
    // An address that names no file is a page's own, which the page reads.
    const page = !path.extname(asked)
    const file = files.get(page ? '/index.html' : asked)
    if (!file) return response.writeHead(404).end()
    const takes = String(request.headers['accept-encoding'] ?? '')
    const coding = /\bbr\b/.test(takes) ? 'br' : /\bgzip\b/.test(takes) ? 'gzip' : undefined
    const body = coding ? file[coding] : file.plain
    const headers = {
      'content-type': file.kind,
      'content-length': body.length,
      'cache-control': page ? 'no-store' : 'public, max-age=31536000, immutable',
      'x-content-type-options': 'nosniff',
      vary: 'accept-encoding',
    }
    if (coding) headers['content-encoding'] = coding
    if (page && !/(?:^|;\s*)device=[0-9a-f]{32}(?:;|$)/.test(request.headers.cookie ?? '')) {
      headers['set-cookie'] = `device=${crypto.randomBytes(16).toString('hex')}; HttpOnly; SameSite=Lax; Path=/`
    }
    response.writeHead(200, headers).end(request.method === 'HEAD' ? undefined : body)
  }
}
