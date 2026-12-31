// Speaks enough of Google's sign-in and Drive v3 to test src/core/drive.rs without Google. Everything lives in memory.
// node drive-stand-in.mjs [port]      prints "listening <port>"
// POST /_set {...}   changes `conf` below;  GET /_state   what is stored, the requests so far, and what a real Google would have refused
// Browser stand-in:  node drive-browser.mjs <address>
import http from 'node:http';
import crypto from 'node:crypto';

const SCOPE = 'https://www.googleapis.com/auth/drive.file', FOLDER = 'application/vnd.google-apps.folder', QUARTER = 256 * 1024;
const conf = {
  client: 'test', secret: 'test', mail: 'deneme@example.com',
  sign: 'yes',        // yes | deny | state (a wrong one) | noscope | silent (never comes back)
  ttl: 3600,          // seconds an access token lives
  quota: 1e12, page: 1000,
  lag: 0,             // new files show up in searches after so many searches
  faults: [],         // [{ on: 'PUT part', skip: 0, times: 1, code: 503, reason: '...', drop: bytes, keep: bytes, forget: true, spoil: true, lose: true }]
};
const codes = new Map(), refresh = new Map(), access = new Map(), files = new Map(), uploads = new Map(), log = [], wrong = [];
const id = (n = 16) => crypto.randomBytes(n).toString('hex');
const md5 = b => crypto.createHash('md5').update(b).digest('hex');
const used = () => [...files.values()].reduce((n, f) => n + (f.data?.length ?? 0), 0);

const fail = (code, reason, message = reason) => ({ code, json: { error: { code, message, errors: [{ domain: 'global', reason, message }] } } });
const look = f => ({ id: f.id, name: f.name, mimeType: f.mimeType, trashed: f.trashed, parents: f.parents, createdTime: f.created, ...(f.data ? { size: String(f.data.length), md5Checksum: f.md5 ?? md5(f.data) } : {}) });
/** Like Google, gives only what `fields` names. */
const pick = (o, fields) => Object.fromEntries((fields ?? 'id,name,mimeType').split(',').filter(k => k in o).map(k => [k, o[k]]));

function fault(on) {
  const f = conf.faults.find(f => f.on === on && (f.skip ?? 0) <= 0 && (f.times ?? 1) > 0);
  for (const g of conf.faults) if (g.on === on && g.skip > 0) g.skip--;
  if (f) f.times = (f.times ?? 1) - 1;
  return f;
}

/** Only the clauses drive.rs uses; anything else is a mistake there. */
function matcher(q) {
  const all = q.split(' and ').reduce((v, p) => (v.length && v.at(-1).includes('{') && !v.at(-1).includes('}') ? v[v.length - 1] += ' and ' + p : v.push(p), v), []);
  const tests = all.map(c => {
    let m;
    if ((m = c.match(/^appProperties has \{ key='([^']+)' and value='([^']+)' \}$/))) return f => f.appProperties?.[m[1]] === m[2];
    if ((m = c.match(/^name='([^']+)'$/))) return f => f.name === m[1];
    if ((m = c.match(/^mimeType='([^']+)'$/))) return f => f.mimeType === m[1];
    if (c === 'trashed=false') return f => !f.trashed && !f.parents.some(p => files.get(p)?.trashed);
    if (c === "'me' in owners") return () => true;
    throw new Error('query: ' + c);
  });
  return f => tests.every(t => t(f));
}

function drive(req, url, body) {
  const token = access.get((req.headers.authorization ?? '').replace('Bearer ', ''));
  if (!token || token.until < Date.now() || !refresh.has(token.refresh)) return fail(401, 'authError', 'Invalid Credentials');
  const path = url.pathname, one = path.match(/^\/drive\/v3\/files\/([^/]+)$/)?.[1], fields = url.searchParams.get('fields');
  if (path === '/drive/v3/about') return fields ? { code: 200, json: { user: conf.mail ? { emailAddress: conf.mail } : {} } } : fail(400, 'required', 'fields');
  const kind = path === '/upload/drive/v3/files' ? (url.searchParams.has('upload_id') ? req.method + ' part' : 'POST upload') : `${req.method} ${one ? (url.searchParams.get('alt') === 'media' ? 'media' : 'file') : 'files'}`;
  const f = fault(kind);
  if (f?.code) return fail(f.code, f.reason ?? 'backendError');

  if (kind === 'POST upload') {
    const j = JSON.parse(body), size = Number(req.headers['x-upload-content-length']);
    for (const [k, v] of Object.entries(j.appProperties ?? {})) if (Buffer.byteLength(k + v) > 124) return fail(400, 'invalid', 'appProperties too long');
    if (j.parents?.some(p => !files.has(p))) return fail(404, 'notFound', 'File not found: ' + j.parents);
    if (used() + size > conf.quota) return fail(403, 'storageQuotaExceeded', "The user's Drive storage quota has been exceeded.");
    const u = id();
    uploads.set(u, { ...j, size, fields, got: Buffer.alloc(0) });
    return { code: 200, head: { location: `http://${req.headers.host}/upload/drive/v3/files?uploadType=resumable&fields=${fields}&upload_id=${u}` } };
  }
  if (kind.endsWith(' part')) {
    const key = url.searchParams.get('upload_id'), u = uploads.get(key);
    if (f?.forget) uploads.delete(key);
    if (!u || f?.forget) return fail(404, 'notFound', 'upload');
    if (req.method === 'DELETE') { uploads.delete(key); return { code: 499 }; }
    if (u.file) return { code: 200, json: pick(look(u.file), u.fields) };
    const r = req.headers['content-range'], m = r?.match(/^bytes (?:(\d+)-(\d+)|\*)\/(\d+)$/);
    if (!m || Number(m[3]) !== u.size) { wrong.push('content-range ' + r); return fail(400, 'badRequest', 'range'); }
    if (m[1] !== undefined) {
      const from = Number(m[1]), to = Number(m[2]);
      if (from !== u.got.length || to - from + 1 !== body.length) { wrong.push(`part ${r} after ${u.got.length}`); return fail(400, 'badRequest', 'offset'); }
      if (to + 1 !== u.size && body.length % QUARTER) { wrong.push('part of ' + body.length); return fail(400, 'badRequest', 'granularity'); }
      u.got = Buffer.concat([u.got, f?.keep === undefined ? body : body.subarray(0, f.keep)]);
    }
    if (u.got.length === u.size) {
      const n = { id: id(), name: u.name, mimeType: 'application/octet-stream', parents: u.parents ?? ['root'], appProperties: u.appProperties, trashed: false, created: new Date(Date.now()).toISOString(), order: files.size, data: u.got, lag: conf.lag, ...(f?.spoil ? { md5: md5('x') } : {}) };
      files.set(n.id, n);
      u.file = n;
      return f?.lose ? { drop: true } : { code: 200, json: pick(look(n), u.fields) };
    }
    return { code: 308, head: u.got.length ? { range: `bytes=0-${u.got.length - 1}` } : {} };
  }
  if (kind === 'GET files') {
    let test;
    try { test = matcher(url.searchParams.get('q') ?? ''); } catch (e) { wrong.push(e.message); return fail(400, 'invalid', e.message); }
    // What the app did not make is not there for it, as with drive.file.
    const all = [...files.values()].filter(f => !f.foreign && (f.lag ?? 0) <= 0 && test(f)).sort((a, b) => b.created.localeCompare(a.created) || b.order - a.order);
    for (const f of files.values()) if (f.lag > 0) f.lag--;
    const from = Number(url.searchParams.get('pageToken') ?? 0), n = Math.min(conf.page, Number(url.searchParams.get('pageSize') ?? 100));
    return { code: 200, json: { files: all.slice(from, from + n).map(look), ...(from + n < all.length ? { nextPageToken: String(from + n) } : {}) } };
  }
  if (kind === 'POST files') {
    const j = JSON.parse(body), n = { id: id(), name: j.name, mimeType: j.mimeType, parents: j.parents ?? ['root'], appProperties: j.appProperties, trashed: false, created: new Date().toISOString(), order: files.size };
    if (j.mimeType !== FOLDER) wrong.push('made ' + j.mimeType);
    files.set(n.id, n);
    return { code: 200, json: pick(look(n), fields) };
  }
  const x = files.get(one);
  if (!x || x.foreign) { if (x) wrong.push(kind + ' of a foreign file'); return fail(404, 'notFound', 'File not found'); }
  if (kind === 'GET file') return { code: 200, json: pick(look(x), fields) };
  if (kind === 'DELETE file') { files.delete(one); return { code: 204 }; }
  if (kind === 'GET media') {
    const from = Number(req.headers.range?.match(/^bytes=(\d+)-$/)?.[1] ?? 0);
    return { code: from ? 206 : 200, data: x.data.subarray(from), drop: f?.drop };
  }
  return fail(400, 'badRequest');
}

function sign(req, url, body) {
  const q = req.method === 'GET' ? url.searchParams : new URLSearchParams(body.toString());
  if (url.pathname === '/auth') {
    const back = q.get('redirect_uri') ?? '';
    const bad = [q.get('client_id') === conf.client, /^http:\/\/127\.0\.0\.1:\d+$/.test(back), q.get('response_type') === 'code', q.get('scope') === SCOPE, q.get('code_challenge_method') === 'S256', /^[\w-]{43}$/.test(q.get('code_challenge') ?? ''), (q.get('state') ?? '').length >= 32].indexOf(false);
    if (bad >= 0) { wrong.push('auth ' + bad); return { code: 400, data: Buffer.from('bad request ' + bad) }; }
    if (conf.sign === 'silent') return { code: 200, data: Buffer.from('waiting') };
    const go = o => ({ code: 302, head: { location: `${back}/?${new URLSearchParams(o)}` } });
    if (conf.sign === 'deny') return go({ error: 'access_denied', state: q.get('state') });
    const code = '4/' + id();
    codes.set(code, { back, challenge: q.get('code_challenge'), scope: conf.sign === 'noscope' ? 'openid' : SCOPE });
    return go({ state: conf.sign === 'state' ? 'somebody-else' : q.get('state'), code, scope: SCOPE });
  }
  const no = (error, code = 400) => ({ code, json: { error, error_description: 'stand-in: ' + error } });
  if (url.pathname === '/revoke') {
    const f = fault('revoke');
    if (f) return no('backend', f.code);
    return refresh.delete(q.get('token')) ? { code: 200, json: {} } : no('invalid_token');
  }
  const f = fault('token');
  if (f) return no(f.reason ?? 'backend', f.code);
  if (q.get('client_id') !== conf.client || q.get('client_secret') !== conf.secret) return no('invalid_client', 401);
  const give = (r, more) => { const a = 'ya29.' + id(); access.set(a, { refresh: r, until: Date.now() + conf.ttl * 1000 }); return { code: 200, json: { access_token: a, expires_in: conf.ttl, token_type: 'Bearer', ...more } }; };
  if (q.get('grant_type') === 'refresh_token') return refresh.has(q.get('refresh_token')) ? give(q.get('refresh_token'), { scope: SCOPE }) : no('invalid_grant');
  const c = codes.get(q.get('code'));
  codes.delete(q.get('code'));
  const sum = crypto.createHash('sha256').update(q.get('code_verifier') ?? '').digest('base64url');
  if (q.get('grant_type') !== 'authorization_code' || !c || c.back !== q.get('redirect_uri') || c.challenge !== sum) { wrong.push('code'); return no('invalid_grant'); }
  const r = '1//' + id();
  refresh.set(r, 1);
  return give(r, { refresh_token: r, scope: c.scope });
}

const server = http.createServer((req, res) => {
  const url = new URL(req.url, 'http://x'), parts = [];
  // A line that breaks after so many bytes of a part.
  const cut = req.method === 'PUT' && req.headers['content-range']?.startsWith('bytes *') === false ? conf.faults.find(f => f.on === 'line' && (f.times ?? 1) > 0 && !(f.skip > 0 && f.skip--)) : null;
  let n = 0;
  req.on('data', b => {
    parts.push(b); n += b.length;
    if (cut && n >= cut.after && (cut.times ?? 1) > 0) {
      cut.times = (cut.times ?? 1) - 1;
      // What came so far counts in steps of 256 KiB, as at Google.
      const u = uploads.get(url.searchParams.get('upload_id'));
      u.got = Buffer.concat([u.got, Buffer.concat(parts).subarray(0, Math.floor(n / QUARTER) * QUARTER)]);
      log.push('cut ' + u.got.length);
      req.socket.destroy();
    }
  });
  req.on('error', () => {});
  req.on('end', () => {
    const body = Buffer.concat(parts);
    if (url.pathname === '/_set') { Object.assign(conf, JSON.parse(body)); return res.end('ok'); }
    if (url.pathname === '/_do') {
      const j = JSON.parse(body);
      if (j.revokeAll) refresh.clear();
      if (j.expire) access.clear();
      if (j.trash) for (const f of files.values()) if (f.name === j.trash) f.trashed = true;
      if (j.cut) for (const f of files.values()) if (f.name === j.cut) f.data = f.data.subarray(0, f.data.length >> 1);
      if (j.foreign) files.set('own', { id: 'own', name: j.foreign, mimeType: FOLDER, parents: ['root'], foreign: true, trashed: false, created: '2020-01-01T00:00:00.000Z', order: -1 });
      return res.end('ok');
    }
    if (url.pathname === '/_state') return res.end(JSON.stringify({ files: [...files.values()].map(f => ({ ...look(f), foreign: !!f.foreign })), uploads: [...uploads.values()].filter(u => !u.file).length, grants: refresh.size, log, wrong }));
    let a;
    try { a = url.pathname.includes('/drive/v3') ? drive(req, url, body) : sign(req, url, body); } catch (e) { wrong.push(String(e)); a = fail(500, 'standIn', String(e)); }
    log.push(`${req.method} ${url.pathname}${req.headers['content-range'] ? ' ' + req.headers['content-range'] : ''}${req.headers.range ? ' ' + req.headers.range : ''} ${a.code ?? 'dropped'}`);
    if (a.drop === true) return req.socket.destroy();
    const data = a.data ?? (a.json ? Buffer.from(JSON.stringify(a.json)) : Buffer.alloc(0));
    res.writeHead(a.code, { 'content-type': a.json ? 'application/json; charset=UTF-8' : a.data && url.pathname === '/auth' ? 'text/html' : 'application/octet-stream', ...(a.code === 204 ? {} : { 'content-length': data.length }), ...a.head });
    if (typeof a.drop === 'number') return res.write(data.subarray(0, a.drop), () => setTimeout(() => req.socket.destroy(), 50));
    res.end(data);
  });
});
server.requestTimeout = 0;
server.listen(Number(process.argv[2] ?? 0), '127.0.0.1', () => console.log('listening ' + server.address().port));
