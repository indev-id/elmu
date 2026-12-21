// Compresses the built app once, at build time, so the server sends ready-made Brotli or gzip files
// instead of compressing the same bytes again for every visitor.
import { readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { brotliCompressSync, constants, gzipSync } from 'node:zlib'

const KINDS = /\.(js|css|html|svg|json|webmanifest)$/
const walk = (dir) => readdirSync(dir).flatMap((n) => { const p = join(dir, n); return statSync(p).isDirectory() ? walk(p) : [p] })
let before = 0, after = 0
for (const file of walk('dist').filter((f) => KINDS.test(f))) {
  const data = readFileSync(file)
  if (data.length < 1024) continue
  const br = brotliCompressSync(data, { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: data.length } })
  writeFileSync(file + '.br', br)
  writeFileSync(file + '.gz', gzipSync(data, { level: 9 }))
  before += data.length; after += br.length
}
console.log(`compressed ${Math.round(before / 1024)} KB to ${Math.round(after / 1024)} KB with Brotli`)
