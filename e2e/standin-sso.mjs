// A stand-in company sign-in service for the browser tests: just enough OpenID Connect for Elmu to sign
// someone in. Its page asks only for an email, so a test can be anyone. Never use it for anything real.
import { createHash, generateKeyPairSync, randomBytes, sign } from 'node:crypto'
import { createServer } from 'node:http'

const ISSUER = 'http://sso:9100'
const CLIENT = { id: 'elmu', secret: 'e2e+sso/secret=1' }
const { privateKey, publicKey } = generateKeyPairSync('rsa', { modulusLength: 2048 })
const KEY = { ...publicKey.export({ format: 'jwk' }), kid: 'e2e-1', alg: 'RS256', use: 'sig' }
const codes = new Map()

const b64 = (b) => Buffer.from(b).toString('base64url')
const escape = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`)
const read = (req) => new Promise((ok) => { let s = ''; req.on('data', (d) => { s += d }); req.on('end', () => ok(new URLSearchParams(s))) })
const json = (res, status, body) => { res.writeHead(status, { 'content-type': 'application/json' }); res.end(JSON.stringify(body)) }
const back = (res, to, params) => { const u = new URL(to); for (const [k, v] of Object.entries(params)) u.searchParams.set(k, v); res.writeHead(302, { location: u.href }); res.end() }

function idToken(email, nonce) {
  const now = Math.floor(Date.now() / 1000)
  const head = b64(JSON.stringify({ alg: 'RS256', typ: 'JWT', kid: KEY.kid }))
  const body = b64(JSON.stringify({ iss: ISSUER, aud: CLIENT.id, sub: `sub-${createHash('sha256').update(email).digest('hex').slice(0, 16)}`,
    email, email_verified: true, iat: now, exp: now + 300, nonce }))
  return `${head}.${body}.${b64(sign('RSA-SHA256', Buffer.from(`${head}.${body}`), privateKey))}`
}

const page = (q) => `<!doctype html><meta charset="utf-8"><title>Lumen sign-in</title>
<body style="font-family: sans-serif; max-width: 360px; margin: 60px auto"><h1>Lumen sign-in</h1><p>A stand-in for a company's sign-in page.</p>
<form method="post" action="/authorize">${['client_id', 'redirect_uri', 'state', 'nonce', 'code_challenge'].map((k) => `<input type="hidden" name="${k}" value="${escape(q.get(k))}">`).join('')}
<label>Work email <input name="email" type="email" required></label><p><button name="go" value="in">Sign in</button> <button name="go" value="cancel" formnovalidate>Cancel</button></p></form>`

createServer(async (req, res) => {
  const url = new URL(req.url, ISSUER)
  if (url.pathname === '/.well-known/openid-configuration') return json(res, 200, {
    issuer: ISSUER, authorization_endpoint: `${ISSUER}/authorize`, token_endpoint: `${ISSUER}/token`, jwks_uri: `${ISSUER}/jwks`,
    response_types_supported: ['code'], subject_types_supported: ['public'], id_token_signing_alg_values_supported: ['RS256'],
    // Basic only, so the tests cover the client secret being encoded.
    token_endpoint_auth_methods_supported: ['client_secret_basic'], code_challenge_methods_supported: ['S256'] })
  if (url.pathname === '/jwks') return json(res, 200, { keys: [KEY] })
  if (url.pathname === '/authorize' && req.method === 'GET') {
    const q = url.searchParams
    if (q.get('client_id') !== CLIENT.id || q.get('response_type') !== 'code' || q.get('code_challenge_method') !== 'S256' || !q.get('scope')?.split(' ').includes('openid')) {
      res.writeHead(400); return res.end('bad request')
    }
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }); return res.end(page(q))
  }
  if (url.pathname === '/authorize' && req.method === 'POST') {
    const f = await read(req)
    if (f.get('go') === 'cancel') return back(res, f.get('redirect_uri'), { error: 'access_denied', state: f.get('state') })
    const code = b64(randomBytes(24))
    codes.set(code, { email: f.get('email').toLowerCase(), nonce: f.get('nonce'), redirect: f.get('redirect_uri'), challenge: f.get('code_challenge') })
    return back(res, f.get('redirect_uri'), { code, state: f.get('state') })
  }
  if (url.pathname === '/token' && req.method === 'POST') {
    const f = await read(req)
    const [id, secret] = Buffer.from((req.headers.authorization ?? '').replace(/^Basic /, ''), 'base64').toString().split(':').map(decodeURIComponent)
    if (id !== CLIENT.id || secret !== CLIENT.secret) return json(res, 401, { error: 'invalid_client' })
    const c = codes.get(f.get('code'))
    codes.delete(f.get('code'))
    const verified = c && b64(createHash('sha256').update(f.get('code_verifier') ?? '').digest()) === c.challenge
    if (!c || !verified || f.get('redirect_uri') !== c.redirect || f.get('grant_type') !== 'authorization_code') return json(res, 400, { error: 'invalid_grant' })
    return json(res, 200, { access_token: b64(randomBytes(24)), token_type: 'Bearer', expires_in: 300, id_token: idToken(c.email, c.nonce) })
  }
  res.writeHead(404); res.end()
}).listen(9100, () => console.log(`stand-in sign-in at ${ISSUER}`))
