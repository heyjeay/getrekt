/**
 * GetRekt's phonebook: install id -> the address that PC can currently be reached on.
 *
 * Quick tunnels hand out a new address every time GetRekt starts, which would break every friend
 * who saved the old one. Each install registers its current address here and friends look it up,
 * so a link keeps working. Only the address passes through: clips, replies and video go straight
 * from the PC that has them, and the invite key never gives us anything to read.
 *
 *   POST /a/<id>            { secret, url?, pubkey? }   register or update, first secret wins
 *   GET  /a/<id>                              { url, pubkey } for friends' apps
 *   POST /m/<id>            { envelope }      leave a sealed message for a PC that's off
 *   GET  /m/<id>?s=<secret>                   { messages } collect your own
 *   POST /m/<id>/clear      { secret, ids }   drop the ones that got through
 *   POST /h/<name>          { id, secret, recovery }   take the next free number for that name
 *   POST /h/<name>/<tag>    { id, secret, recovery }   take a particular one, first claim wins
 *   POST /h/<name>/<tag>/r  { id, secret, code }       move a name to a new PC with its code
 *   GET  /h/<name>/<tag>                               { id } so a friend can be looked up
 *   GET  /<id>?k=<key>                        sends a browser on to that PC's watch page
 *
 * A name only ever leads to an id, and an id only ever leads to an address. The key that actually
 * opens somebody's clips never passes through here, so looking a name up gets you far enough to
 * ask to be friends and no further.
 *
 * Mailboxes hold friend requests for a PC that was off when somebody knocked. Each one is sealed
 * to the recipient's published key before it gets here, so what we store is bytes we can't read:
 * a request carries the asker's own key, and that stays as private as everything else.
 */

/** Long enough to survive a PC being off over a weekend, short enough that dead installs fall out. */
const TTL_SECONDS = 60 * 60 * 24 * 14
/** A sealed knock is a few hundred bytes; this is room to spare and not room to abuse. */
const MOST_ENVELOPE = 8 * 1024
/** Enough that nobody loses a real request, few enough that a mailbox can't be filled as a prank. */
const MOST_WAITING = 20
/** Unanswered mail doesn't deserve to outlive the address it was left at. */
const MAIL_TTL_SECONDS = 60 * 60 * 24 * 14
const mailKey = (id) => `m:${id}`
const CORS = { 'access-control-allow-origin': '*', 'access-control-allow-headers': 'content-type', 'access-control-allow-methods': 'GET,POST,OPTIONS' }

const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json', ...CORS } })

/** Ids and secrets are hex from the app; anything else is a mistake or someone poking. */
const isToken = (value, length) => typeof value === 'string' && new RegExp(`^[a-f0-9]{${length}}$`).test(value)
/** Ids are kept short so an invite link stays short; older installs used the full 32. */
const isId = (value) => isToken(value, '8,32')

/** Names are what people type at each other: a handle and four digits, kept lowercase. */
const isName = (value) => typeof value === 'string' && /^[a-z0-9_]{3,20}$/.test(value.toLowerCase())
const isTag = (value) => typeof value === 'string' && /^[0-9]{2,4}$/.test(value)
const nameKey = (name, tag) => `n:${name.toLowerCase()}#${tag}`
/** Numbers read like people write them: Jeay#01, then #02, and wider only once they run out. */
const asTag = (number) => String(number).padStart(2, '0')

/** The code that moves a name to another PC is kept as a hash, never as itself. */
async function scramble(code) {
  const bytes = new TextEncoder().encode(`getrekt:${code.trim().toUpperCase()}`)
  const digest = await crypto.subtle.digest('SHA-256', bytes)
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join('')
}

/** The lowest number nobody has taken for this name. */
async function nextFreeTag(env, name) {
  for (let number = 1; number <= 300; number++) {
    const tag = asTag(number)
    if (!(await env.HOSTS.get(nameKey(name, tag)))) return tag
  }
  return null
}

const isAddress = (value) => {
  if (typeof value !== 'string' || value.length > 200) return false
  try {
    const url = new URL(value)
    return url.protocol === 'https:' || url.protocol === 'http:'
  } catch {
    return false
  }
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url)
    const parts = url.pathname.split('/').filter(Boolean)
    // `/a/<id>` and `/h/<name>/<tag>` are the app talking to us; `/<id>` is a link someone was sent.
    const kind = parts[0] === 'a' ? 'a' : parts[0] === 'h' ? 'h' : parts[0] === 'm' ? 'm' : 'j'
    const id = kind === 'a' || kind === 'm' ? parts[1] : parts[0]

    if (request.method === 'OPTIONS') return new Response(null, { status: 204, headers: CORS })

    // --- names ---------------------------------------------------------------------------------
    if (kind === 'h') {
      const [, name, tag, extra] = parts
      if (!isName(name)) return json({ error: 'That name is not one we can store' }, 400)

      // `POST /h/<name>` with no number: we pick the lowest one going.
      if (!tag) {
        if (request.method !== 'POST') return json({ error: 'Not found' }, 404)
        const body = await request.json().catch(() => null)
        if (!body || !isId(body.id) || !isToken(body.secret, 32)) return json({ error: 'Bad claim' }, 400)
        const free = await nextFreeTag(env, name)
        if (!free) return json({ error: 'That name is spoken for' }, 409)
        const entry = { id: body.id, secret: body.secret, recovery: body.recovery ?? '', at: Date.now() }
        await env.HOSTS.put(nameKey(name, free), JSON.stringify(entry), { expirationTtl: TTL_SECONDS })
        return json({ ok: true, name: `${name.toLowerCase()}#${free}` })
      }

      if (!isTag(tag)) return json({ error: 'That name is not one we can store' }, 400)
      const key = nameKey(name, tag)

      // `POST /h/<name>/<tag>/r`: the same name, moving to a different PC.
      if (extra === 'r') {
        if (request.method !== 'POST') return json({ error: 'Not found' }, 404)
        const body = await request.json().catch(() => null)
        if (!body || !isId(body.id) || !isToken(body.secret, 32) || typeof body.code !== 'string') {
          return json({ error: 'Bad recovery' }, 400)
        }
        const taken = await env.HOSTS.get(key, 'json')
        if (!taken) return json({ error: 'Nobody goes by that' }, 404)
        if (!taken.recovery || taken.recovery !== (await scramble(body.code))) {
          return json({ error: 'That code does not match' }, 403)
        }
        // The new PC takes it over, keeping the same code so it can be moved again.
        const entry = { id: body.id, secret: body.secret, recovery: taken.recovery, at: Date.now() }
        await env.HOSTS.put(key, JSON.stringify(entry), { expirationTtl: TTL_SECONDS })
        return json({ ok: true, name: `${name.toLowerCase()}#${tag}` })
      }

      if (request.method === 'GET') {
        const taken = await env.HOSTS.get(key, 'json')
        return taken ? json({ id: taken.id }) : json({ error: 'Nobody goes by that' }, 404)
      }

      if (request.method === 'POST') {
        const body = await request.json().catch(() => null)
        if (!body || !isId(body.id) || !isToken(body.secret, 32)) return json({ error: 'Bad claim' }, 400)

        // First claim wins, and only the PC that made it can renew or move it.
        const taken = await env.HOSTS.get(key, 'json')
        if (taken && taken.secret !== body.secret) return json({ error: 'Somebody already goes by that' }, 409)

        const entry = { id: body.id, secret: body.secret, recovery: body.recovery ?? taken?.recovery ?? '', at: Date.now() }
        await env.HOSTS.put(key, JSON.stringify(entry), { expirationTtl: TTL_SECONDS })
        return json({ ok: true, name: `${name.toLowerCase()}#${tag}` })
      }

      return json({ error: 'Not found' }, 404)
    }
    if (!id || !isId(id)) {
      if (url.pathname === '/') return new Response('GetRekt phonebook. Nothing to see here.', { headers: { 'content-type': 'text/plain' } })
      return json({ error: 'Not found' }, 404)
    }

    if (kind === 'a' && request.method === 'POST') {
      const body = await request.json().catch(() => null)
      const given = body ?? {}
      const address = given.url === undefined || given.url === null ? undefined : given.url
      const pubkey = given.pubkey === undefined || given.pubkey === null ? undefined : given.pubkey
      if (!body || !isToken(given.secret, 32)) return json({ error: 'Bad registration' }, 400)
      if (address !== undefined && !isAddress(address)) return json({ error: 'Bad registration' }, 400)
      if (pubkey !== undefined && !isToken(pubkey, 64)) return json({ error: 'Bad registration' }, 400)
      // A PC with sharing off still publishes a key so mail can reach it, and one that hasn't
      // updated yet still publishes only an address. Neither half alone is nothing to say.
      if (address === undefined && pubkey === undefined) return json({ error: 'Bad registration' }, 400)

      // Trust on first use: whoever registered an id first is the only one who can move it.
      const existing = await env.HOSTS.get(id, 'json')
      if (existing && existing.secret !== given.secret) return json({ error: 'That id belongs to someone else' }, 403)

      // Whatever this call left out keeps whatever it already said.
      const entry = {
        url: address === undefined ? existing?.url : address,
        pubkey: pubkey === undefined ? existing?.pubkey : pubkey,
        secret: given.secret,
        at: Date.now(),
      }
      await env.HOSTS.put(id, JSON.stringify(entry), { expirationTtl: TTL_SECONDS })
      return json({ ok: true })
    }

    const entry = await env.HOSTS.get(id, 'json')

    if (kind === 'a' && request.method === 'GET') {
      // `url` can be missing for a PC with sharing off: it can still be written to.
      return entry ? json({ url: entry.url ?? null, pubkey: entry.pubkey ?? null }) : json({ error: 'Nobody here' }, 404)
    }

    // --- mailboxes -----------------------------------------------------------------------------
    if (kind === 'm') {
      const waiting = (await env.HOSTS.get(mailKey(id), 'json')) ?? []

      // Anyone may leave one, the same as anyone may knock on a door. It arrives already sealed to
      // the owner's published key, so leaving one tells us nothing and reading it is theirs alone.
      if (request.method === 'POST' && parts[2] === undefined) {
        const body = await request.json().catch(() => null)
        const envelope = body && body.envelope
        if (typeof envelope !== 'string' || !envelope || envelope.length > MOST_ENVELOPE) {
          return json({ error: 'Bad message' }, 400)
        }
        // There has to be somebody to read it: an id with no published key isn't a mailbox.
        if (!entry || !entry.pubkey) return json({ error: 'Nobody here' }, 404)
        if (waiting.length >= MOST_WAITING) return json({ error: 'That mailbox is full' }, 429)
        // The same envelope twice is a retry, not a second knock.
        if (!waiting.some((one) => one.envelope === envelope)) {
          waiting.push({ mid: crypto.randomUUID().slice(0, 8), at: Date.now(), envelope })
          await env.HOSTS.put(mailKey(id), JSON.stringify(waiting), { expirationTtl: MAIL_TTL_SECONDS })
        }
        return json({ ok: true })
      }

      // Only the PC that registered the id can read, or drop, what was left for it.
      const asked = request.method === 'GET' ? url.searchParams.get('s') : (await request.clone().json().catch(() => null))?.secret
      if (!isToken(asked || '', 32) || !entry || entry.secret !== asked) return json({ error: 'Not yours' }, 403)

      if (request.method === 'GET' && parts[2] === undefined) {
        // Left in place until the app says it has them, so a crash mid-collect loses nothing.
        return json({ messages: waiting })
      }

      if (request.method === 'POST' && parts[2] === 'clear') {
        const body = await request.json().catch(() => null)
        const ids = body && Array.isArray(body.ids) ? body.ids : []
        const left = waiting.filter((one) => !ids.includes(one.mid))
        await env.HOSTS.put(mailKey(id), JSON.stringify(left), { expirationTtl: MAIL_TTL_SECONDS })
        return json({ ok: true, left: left.length })
      }

      return json({ error: 'Not found' }, 404)
    }

    // A link someone pasted into a browser: hand them on to the PC that has the clips.
    if (kind === 'j' && request.method === 'GET') {
      const key = url.searchParams.get('k') ?? ''
      if (!entry) {
        return new Response('That GetRekt PC is offline right now. Ask them to open GetRekt and try again.', {
          status: 503,
          headers: { 'content-type': 'text/plain' },
        })
      }
      return Response.redirect(`${entry.url}/?k=${encodeURIComponent(key)}`, 302)
    }

    return json({ error: 'Not found' }, 404)
  },
}
