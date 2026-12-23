import http from 'node:http'

const portIndex = process.argv.indexOf('--port')
const port = Number(portIndex >= 0 ? process.argv[portIndex + 1] : 3217)
const host = '127.0.0.1'

const page = `<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>T10 Vitest preview</title></head>
<body><h1>T10_VITEST_PREVIEW</h1><p>Local fixture page; no network resources.</p></body>
</html>
`

const server = http.createServer((request, response) => {
  if (request.method === 'GET' && (request.url === '/' || request.url === '/index.html')) {
    response.writeHead(200, { 'content-type': 'text/html; charset=utf-8' })
    response.end(page)
    return
  }
  response.writeHead(404, { 'content-type': 'text/plain; charset=utf-8' })
  response.end('not found')
})

server.listen(port, host, () => {
  console.log(`t10-vitest preview listening on http://${host}:${port}/`)
})
