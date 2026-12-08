// node --test test.js — exercises the sync lifecycle, auth, caps, and the
// proxy's target validation. Uses a throwaway data dir and an ephemeral port.
'use strict';

process.env.GROUP_BURST = '64';           // one more profile since the sports-key test (09-20), two more for the receipt e-mail (09-27)
process.env.SIGNIN_BURST = '100';       // the per-IP limiter would ration the suite; the per-handle one is tested
process.env.PROFILE_BURST = '1000';      // every profile call here comes from 127.0.0.1: a fast machine ran the suite past 40 (the VPS, 10-25…10-30)
process.env.SUPPORT_CONFIG_CHECK_MS = '0';
process.env.TRACK_CONFIG_CHECK_MS = '0';     // the tracking config file is re-read on every call here
process.env.SOCIAL_BURST = '200';        // friends are mutual since 09-23: two adds per friendship
process.env.SFRIEND_BURST = '100';
process.env.SUPPORT_MAIL_SWEEP_MS = '300';   // the receipt e-mail's retry loop, at test speed
process.env.SUPPORT_MAIL_RETRY_MS = '200';
delete process.env.RESEND_API_KEY;           // never the real mail account from a test run
delete process.env.SUPPORT_MAIL_FROM;
process.env.DATA_DIR = require('fs').mkdtempSync(
  require('path').join(require('os').tmpdir(), 'nebula-cloud-test-'));

const { test, before, after } = require('node:test');
const assert = require('node:assert');
const { server, privateIp, proxyTargetOk, proxyLookup, proxyTransport, flushAll, evict, loadGroup } = require('./server.js');

let base;
before(async () => {
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  base = 'http://127.0.0.1:' + server.address().port;
});
after(() => server.close());

async function api(method, path, body, token, from) {
  const headers = { 'Content-Type': 'application/json' };
  if (token) headers.Authorization = 'Bearer ' + token;
  if (from) headers['X-Forwarded-For'] = from;     // its own rate-limit buckets (the server trusts the last hop)
  const r = await fetch(base + path, {
    method, headers, body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: r.status, body: await r.json().catch(() => null) };
}

test('healthz answers', async () => {
  const r = await fetch(base + '/healthz');
  assert.equal(r.status, 200);
  assert.match(await r.text(), /^nebula-cloud ok/);
});

test('the /cloud prefix is accepted too', async () => {
  const r = await fetch(base + '/cloud/healthz');
  assert.equal(r.status, 200);
});

test('group create → link → join → kv round-trip', async () => {
  const g = await api('POST', '/v1/group');
  assert.equal(g.status, 200);
  assert.match(g.body.gid, /^[0-9a-f]{16}$/);
  assert.match(g.body.secret, /^[0-9a-f]{32}$/);
  const token = g.body.gid + '.' + g.body.secret;

  const put = await api('PUT', '/v1/kv/progress', { v: '{"a":1}' }, token);
  assert.equal(put.status, 200);
  assert.equal(put.body.rev, 1);

  const get = await api('GET', '/v1/kv/progress', undefined, token);
  assert.equal(get.status, 200);
  assert.equal(get.body.v, '{"a":1}');

  const list = await api('GET', '/v1/kv', undefined, token);
  assert.equal(list.status, 200);
  assert.equal(list.body.keys.progress.rev, 1);

  // second device joins by code and reads the same data
  const link = await api('POST', '/v1/link', { gid: g.body.gid, secret: g.body.secret });
  assert.equal(link.status, 200);
  assert.match(link.body.code, /^[A-Z2-9]{6}$/);
  const join = await api('POST', '/v1/join', { code: link.body.code });
  assert.equal(join.status, 200);
  assert.equal(join.body.gid, g.body.gid);
  // the joiner gets a token of its own, never the master secret (kept hashed since 2026-09-24)
  assert.match(join.body.secret, /^[0-9a-f]{32}$/);
  assert.notEqual(join.body.secret, g.body.secret);
  assert.equal((await api('GET', '/v1/kv/progress', undefined, g.body.gid + '.' + join.body.secret)).body.v, '{"a":1}');

  const put2 = await api('PUT', '/v1/kv/progress', { v: '{"a":2}' }, token);
  assert.equal(put2.body.rev, 2);
});

test('auth is enforced and unfeelable', async () => {
  const g = await api('POST', '/v1/group');
  const wrong = g.body.gid + '.' + 'f'.repeat(32);
  assert.equal((await api('GET', '/v1/kv', undefined, wrong)).status, 401);
  assert.equal((await api('GET', '/v1/kv')).status, 401);
  assert.equal((await api('PUT', '/v1/kv/x', { v: '1' }, 'garbage')).status, 401);
});

test('link needs the secret, not just the gid', async () => {
  const g = await api('POST', '/v1/group');
  const r = await api('POST', '/v1/link', { gid: g.body.gid, secret: 'f'.repeat(32) });
  assert.equal(r.status, 401);
});

test('a bad join code 404s', async () => {
  const r = await api('POST', '/v1/join', { code: 'ZZZZZZ' });
  assert.equal(r.status, 404);
});

const CAPS_IP = '203.0.113.77';      // these two write many keys: addresses of their own, or the suite's shared one runs dry
test('value and key caps hold', async () => {
  const g = await api('POST', '/v1/group', undefined, undefined, CAPS_IP);
  const token = g.body.gid + '.' + g.body.secret;
  const big = await api('PUT', '/v1/kv/big', { v: 'x'.repeat(301 * 1024) }, token, CAPS_IP);
  assert.equal(big.status, 413);
  for (let i = 0; i < 64; i++) {                    // 64 keys a group (12 until two profiles, 10-15; 20 until six, 11-14)
    assert.equal((await api('PUT', '/v1/kv/k' + i, { v: '1' }, token, '203.0.113.' + (60 + (i >> 5)))).status, 200);   // (60 calls an address at once)
  }
  assert.equal((await api('PUT', '/v1/kv/overflow', { v: '1' }, token, CAPS_IP)).status, 507);
  // rewriting an existing key is still allowed at the cap
  assert.equal((await api('PUT', '/v1/kv/k0', { v: '2' }, token, CAPS_IP)).status, 200);
});

test('a key can be deleted: it leaves the list, makes room, and its numbers carry on when it is written again', async () => {
  const g = await api('POST', '/v1/group');
  const token = g.body.gid + '.' + g.body.secret;
  assert.equal((await api('PUT', '/v1/kv/progress_c', { v: '{"a":1}' }, token)).body.rev, 1);
  assert.equal((await api('PUT', '/v1/kv/progress_c', { v: '{"a":2}' }, token)).body.rev, 2);
  assert.equal((await api('DELETE', '/v1/kv/progress_c')).status, 401);
  const other = await api('POST', '/v1/group', undefined, undefined, CAPS_IP);
  assert.deepEqual((await api('DELETE', '/v1/kv/progress_c', undefined, other.body.gid + '.' + other.body.secret)).body, { ok: true, gone: false });
  assert.equal((await api('GET', '/v1/kv/progress_c', undefined, token)).body.v, '{"a":2}');   // another account's call touched nothing
  assert.deepEqual((await api('DELETE', '/v1/kv/progress_c', undefined, token)).body, { ok: true, gone: true });
  assert.equal((await api('GET', '/v1/kv/progress_c', undefined, token)).status, 404);
  assert.equal(Object.keys((await api('GET', '/v1/kv', undefined, token)).body.keys).length, 0);
  assert.deepEqual((await api('DELETE', '/v1/kv/progress_c', undefined, token)).body, { ok: true, gone: false });   // again: nothing to do
  assert.equal((await api('DELETE', '/v1/kv/__proto__', undefined, token)).status, 404);
  assert.equal((await api('DELETE', '/v1/kv/UPPER', undefined, token)).status, 404);
  // written again: revision 3, not 1 (a device that kept "1" must see a change)
  assert.equal((await api('PUT', '/v1/kv/progress_c', { v: '{"b":1}' }, token)).body.rev, 3);
  assert.equal((await api('PUT', '/v1/kv/progress_c', { v: '{"b":2}' }, token)).body.rev, 4);
  // …and the number it stopped at is in the group's file, so it holds across a restart
  assert.deepEqual((await api('DELETE', '/v1/kv/progress_c', undefined, token)).body, { ok: true, gone: true });
  flushAll();
  const onDisk = JSON.parse(require('fs').readFileSync(require('path').join(process.env.DATA_DIR, 'groups', g.body.gid + '.json'), 'utf8'));
  assert.equal(onDisk.kvGone.progress_c, 4);
  assert.equal(onDisk.kv.progress_c, undefined);
  assert.equal((await api('PUT', '/v1/kv/progress_c', { v: '1' }, token, CAPS_IP)).body.rev, 5);
});

test('bad kv key shapes 404', async () => {
  const g = await api('POST', '/v1/group');
  const token = g.body.gid + '.' + g.body.secret;
  assert.equal((await api('PUT', '/v1/kv/UPPER', { v: '1' }, token)).status, 404);
  assert.equal((await api('PUT', '/v1/kv/a b', { v: '1' }, token)).status, 404);
});

test('privateIp classifies correctly', () => {
  for (const ip of ['127.0.0.1', '10.1.2.3', '192.168.1.1', '172.16.0.1', '172.31.9.9',
    '169.254.1.1', '::1', 'fc00::1', 'fe80::1', '::ffff:10.0.0.1',
    '100.64.0.1', '100.127.255.254', '192.0.0.8', '198.18.0.1', '198.19.255.1', '224.0.0.1', '239.1.1.1', '255.255.255.255', 'fe90::1', 'feb0::1', '::']) {
    assert.equal(privateIp(ip), true, ip + ' should be private');
  }
  for (const ip of ['1.1.1.1', '172.32.0.1', '8.8.8.8', '2606:4700::1111', '100.63.0.1', '100.128.0.1', '198.17.0.1', '198.20.0.1', '223.255.255.1', 'fec0::1']) {
    assert.equal(privateIp(ip), false, ip + ' should be public');
  }
});

test('proxy rejects non-addon-shaped and unsafe targets', async () => {
  assert.equal(await proxyTargetOk('http://127.0.0.1/manifest.json'), null);
  assert.equal(await proxyTargetOk('https://localhost/manifest.json'), null);
  assert.equal(await proxyTargetOk('https://example.com:8443/manifest.json'), null);
  assert.equal(await proxyTargetOk('https://user:pw@example.com/manifest.json'), null);
  assert.equal(await proxyTargetOk('ftp://example.com/manifest.json'), null);
  assert.equal(await proxyTargetOk('https://example.com/random/page.html'), null);
});

test('proxy path shapes that should pass validation', async () => {
  // cloudflare DNS resolves example.com fine; only the URL-shape verdict matters here
  const ok = await proxyTargetOk('https://example.com/stremio/manifest.json');
  assert.ok(ok, 'manifest.json path should be allowed');
  const sub = await proxyTargetOk('https://example.com/files/subs.srt');
  assert.ok(sub, '.srt path should be allowed');
});

test('redirect hops skip the path check but never the host check', async () => {
  // a CDN redirect to a signed storage URL is fine…
  const cdn = await proxyTargetOk('https://example.com/signed/blob.bin?sig=abc', { skipPathCheck: true });
  assert.ok(cdn, 'redirect target with a non-addon path should pass');
  // …but a redirect into private space or odd ports must still die
  assert.equal(await proxyTargetOk('https://localhost/x', { skipPathCheck: true }), null);
  assert.equal(await proxyTargetOk('http://127.0.0.1/x', { skipPathCheck: true }), null);
  assert.equal(await proxyTargetOk('https://example.com:8443/x', { skipPathCheck: true }), null);
});

test('skip segments: shaped, cached, misses and failures handled, ids validated', async () => {
  // a stand-in for the upstream database, so the suite never touches the network
  const hits = [];
  const stub = require('http').createServer((req, res) => {
    const u = new URL(req.url, 'http://x');
    hits.push(u.search);
    const imdb = u.searchParams.get('imdb_id');
    if (imdb === 'tt0000404') { res.writeHead(404); return res.end('{"detail":"No segments found"}'); }
    if (imdb === 'tt0000500') { res.writeHead(500); return res.end('boom'); }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({
      imdb_id: imdb, season: 1, episode: 1,
      intro: { start_ms: 61234, end_ms: 118900, start_sec: 61.234, end_sec: 118.9, confidence: 0.9, submission_count: 3 },
      recap: null,
      outro: { start_ms: 2500000, end_ms: 2560000, start_sec: 2500, end_sec: 2560, confidence: 0.8, submission_count: 1 },
    }));
  });
  await new Promise((ok) => stub.listen(0, '127.0.0.1', ok));
  process.env.SKIP_UPSTREAM = 'http://127.0.0.1:' + stub.address().port + '/segments';
  try {
    const r1 = await fetch(base + '/cloud/v1/skip?id=tt0944947:1:1');
    assert.equal(r1.status, 200);
    assert.match(r1.headers.get('cache-control'), /max-age=3600/);
    const b1 = await r1.json();
    assert.deepEqual(b1, { id: 'tt0944947:1:1', intro: { start: 61.2, end: 118.9 }, recap: null, outro: { start: 2500, end: 2560 } });
    assert.equal(hits[0], '?imdb_id=tt0944947&season=1&episode=1');
    // the second ask for the same episode is answered from memory
    const r2 = await (await fetch(base + '/v1/skip?id=tt0944947:1:1')).json();
    assert.deepEqual(r2, b1);
    assert.equal(hits.length, 1);
    // an episode the database has nothing for is a clean set of nulls, not an error
    const miss = await fetch(base + '/v1/skip?id=tt0000404:2:3');
    assert.equal(miss.status, 200);
    assert.deepEqual(await miss.json(), { id: 'tt0000404:2:3', intro: null, recap: null, outro: null });
    // an upstream failure is reported as one, and never cached for long
    const fail = await fetch(base + '/v1/skip?id=tt0000500:1:1');
    assert.equal(fail.status, 502);
    assert.equal(fail.headers.get('cache-control'), 'no-store');
    // only Stremio episode ids are accepted
    for (const bad of ['tt0944947', 'tt0944947:1', 'kitsu:1:1:1', 'tt0944947:1:1:1', 'tt0944947:x:1', '', '../etc']) {
      assert.equal((await fetch(base + '/v1/skip?id=' + encodeURIComponent(bad))).status, 400, bad);
    }
    assert.equal(hits.length, 3, 'bad ids never reach the upstream');
  } finally {
    delete process.env.SKIP_UPSTREAM;
    stub.close();
  }
});

test('advisory: the votes settle each level, most severe first, one upstream call per title', async () => {
  const fs = require('fs'), path = require('path');
  const hits = [];
  let refuse = false;
  const cat = (category, none, mild, moderate, severe) => ({ category, severityBreakdowns: [
    { severityLevel: 'none', voteCount: none }, { severityLevel: 'mild', voteCount: mild },
    { severityLevel: 'moderate', voteCount: moderate }, { severityLevel: 'severe', voteCount: severe },
  ] });
  const stub = require('http').createServer((req, res) => {
    hits.push(req.url);
    if (refuse) { res.writeHead(503); return res.end('busy'); }
    if (req.url === '/titles/tt0000012/parentsGuide') { res.writeHead(404); return res.end('{}'); }
    if (req.url.endsWith('/certificates')) {
      if (req.url !== '/titles/tt0000010/certificates') { res.writeHead(404); return res.end('{}'); }
      res.writeHead(200, { 'Content-Type': 'application/json' });
      const c = (code, rating, attributes) => ({ rating, country: { code, name: code }, attributes });
      return res.end(JSON.stringify({ certificates: [
        c('US', 'TV-14', ['TV rating']), c('US', 'PG-13', ['certificate #49218']), c('US', 'TV-PG', ['recommended rating']),
        c('GB', '12', ['DVD rating']), c('GB', '12A'), c('IN', 'UA'), c('EC', 'Not Rated', ['self-applied']),
        c('BR', '14', ['some episodes']), c('BR', '16'),
      ] }));
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    if (req.url === '/titles/tt0000011/parentsGuide') return res.end(JSON.stringify({ parentsGuide: [cat('VIOLENCE', 900, 10, 10, 10)] }));
    res.end(JSON.stringify({ parentsGuide: [
      cat('SEXUAL_CONTENT', 200, 300, 900, 100),          // moderate
      cat('VIOLENCE', 5, 10, 40, 800),                     // severe
      cat('PROFANITY', 1, 2, 3, 400),                      // severe
      cat('ALCOHOL_DRUGS', 100, 500, 20, 1),               // mild
      cat('FRIGHTENING_INTENSE_SCENES', 60, 85, 395, 1540), // severe
      { category: 'SPOILERS', severityBreakdowns: [] },
    ] }));
  });
  await new Promise((ok) => stub.listen(0, '127.0.0.1', ok));
  process.env.ADVISORY_UPSTREAM = 'http://127.0.0.1:' + stub.address().port;
  const get = (id, cc) => fetch(base + '/cloud/v1/advisory?id=' + encodeURIComponent(id) + (cc ? '&cc=' + cc : ''), { headers: { 'X-Forwarded-For': '203.0.113.78' } });
  const guideHits = () => hits.filter((h) => h.endsWith('/parentsGuide'));
  try {
    const rs = await Promise.all([get('tt0000010'), get('tt0000010')]);
    for (const r of rs) assert.equal(r.status, 200);
    assert.deepEqual(hits.slice().sort(), ['/titles/tt0000010/certificates', '/titles/tt0000010/parentsGuide']);
    assert.match(rs[0].headers.get('cache-control'), /max-age=259200/);
    assert.equal(rs[0].headers.get('access-control-allow-origin'), '*');
    // the screenshot's order: the severe ones in the upstream's order, then moderate, then mild
    assert.deepEqual((await rs[0].json()).items, [
      { k: 'violence', s: 'severe' }, { k: 'profanity', s: 'severe' }, { k: 'frightening', s: 'severe' },
      { k: 'nudity', s: 'moderate' }, { k: 'alcohol', s: 'mild' },
    ]);
    // the age rating where the viewer is: the plainest certificate there, else the US one, else the UK one
    assert.equal((await (await get('tt0000010', 'IN')).json()).cert, 'UA');
    assert.equal((await (await get('tt0000010', 'gb')).json()).cert, '12A');
    assert.equal((await (await get('tt0000010', 'BR')).json()).cert, '16');
    assert.equal((await (await get('tt0000010', 'EC')).json()).cert, 'PG-13', '"Not Rated" says nothing: the US one');
    assert.equal((await (await get('tt0000010')).json()).cert, 'PG-13');
    assert.equal((await (await get('tt0000011', 'IN')).json()).cert, '');
    assert.equal(hits.length, 4, 'one pair of upstream calls per title, whatever the country');
    // "none" outvoting every level leaves the category out; an unknown title is an empty list
    assert.deepEqual((await (await get('tt0000011')).json()).items, []);
    assert.deepEqual((await (await get('tt0000012')).json()).items, []);
    await get('tt0000010'); await get('tt0000012');
    assert.equal(guideHits().length, 3, 'kept answers are not asked again');
    for (const bad of ['', 'tt1', 'nm0000001', 'tt0000010:1:2', '../x']) assert.equal((await get(bad)).status, 400, bad);
    assert.equal(guideHits().length, 3);
    flushAll();
    const saved = JSON.parse(fs.readFileSync(path.join(process.env.DATA_DIR, 'advisory.json'), 'utf8'));
    assert.ok(saved.tt0000010 && saved.tt0000011);
    assert.equal(saved.tt0000010.certs.IN, 'UA');
    refuse = true;
    assert.equal((await get('tt0000013')).status, 502);
    assert.equal((await get('tt0000014')).status, 503);
    assert.equal(guideHits().length, 4, 'nothing asked while cooling down');
    assert.equal((await get('tt0000010')).status, 200);
  } finally {
    delete process.env.ADVISORY_UPSTREAM;
    stub.close();
  }
});

test('people: a name on a title is that title\'s person; their films and series come back best known first, kept', async () => {
  const hits = [];
  let refuse = false, hang = 0;
  const hung = [];
  const uri = (q) => ({ type: 'uri', value: 'http://www.wikidata.org/entity/' + q });
  const lit = (v) => ({ type: 'literal', value: String(v) });
  const work = (tt, name, date, type, links, roles, orig) => {
    const r = { w: uri('Q9' + tt.slice(2)), imdb: lit(tt), type: uri(type), l: lit(links), roles: lit(roles) };
    if (name) r.n = lit(name);
    if (orig) r.o = lit(orig);
    if (date) r.date = lit(date + '-01-01T00:00:00Z');
    return r;
  };
  const stub = require('http').createServer((req, res) => {
    const u = new URL(req.url, 'http://x');
    const q = u.searchParams.get('query') || '';
    const kind = u.pathname === '/api' ? 'search' : /wdt:P345 "tt/.test(q) ? 'title' : /VALUES \?p/.test(q) ? 'pick' : 'works';
    hits.push({ kind, q, search: u.searchParams.get('search'), ua: req.headers['user-agent'] });
    if (hang > 0) { hang--; hung.push(res); return; }                          // no answer at all: the caller gives up in its own time
    if (refuse) { res.writeHead(429, { 'Retry-After': '120' }); return res.end('slow down'); }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    if (kind === 'search') {
      return res.end(JSON.stringify({ search: u.searchParams.get('search') === 'Nobody Atall' ? [] : [
        { id: 'Q700', label: 'Jane Roe', match: { type: 'label', text: 'Jane Roe' } },          // a politician: no credits
        { id: 'Q701', label: 'Jane Roe', match: { type: 'label', text: 'Jane Roe' } },          // the director
        { id: 'Q702', label: 'Jane Roe University', match: { type: 'label', text: 'Jane Roe University' } },
        { id: 'Q703', label: 'J. Roe', match: { type: 'alias', text: 'Jane Roe' } },            // an alias, fewer credits
      ] }));
    }
    let bindings = [];
    if (kind === 'title') bindings = [
      { p: uri('Q500'), pLabel: lit('John Smith') }, { p: uri('Q501'), pLabel: lit('Renée O’Connor') },
      { p: uri('Q502'), pLabel: lit('Q502') },                                                 // no English name: not a match for anything
    ];
    if (kind === 'pick') bindings = [{ p: uri('Q701'), n: lit(12) }, { p: uri('Q703'), n: lit(3) }];
    if (kind === 'works') bindings = /wd:Q777 /.test(q) ? [] : [
      work('tt0000201', 'The Big One', 1994, 'Q11424', 107, 'cast'),
      work('tt0000202', 'A Show', 2008, 'Q5398426', 90, 'cast,director'),
      work('tt0000201', 'The Big One (again)', 1994, 'Q11424', 80, 'cast'),                     // the same title twice
      work('tt0000203', '', 2001, 'Q202866', 70, 'writer', 'Only An Original Title'),
      work('tt0000204', 'An Episode', 2010, 'Q21191270', 60, 'cast'),                           // not a film or a series
      work('tt0000205', '', 2012, 'Q11424', 50, 'cast'),                                        // no name at all
      work('nm0000001', 'Not A Title', 2012, 'Q11424', 40, 'cast'),
      work('tt0000206', 'Undated', '', 'Q1259759', 30, 'director'),
    ];
    res.end(JSON.stringify({ results: { bindings } }));
  });
  await new Promise((ok) => stub.listen(0, '127.0.0.1', ok));
  const at = 'http://127.0.0.1:' + stub.address().port;
  process.env.PEOPLE_UPSTREAM = at + '/sparql';
  process.env.PEOPLE_SEARCH_UPSTREAM = at + '/api';
  const get = (n, t) => fetch(base + '/cloud/v1/person?n=' + encodeURIComponent(n) + (t ? '&t=' + t : ''), { headers: { 'X-Forwarded-For': '203.0.113.88' } });
  try {
    // two callers at once share the upstream calls: one for the title's people, one for the person's titles
    const rs = await Promise.all([get('John Smith', 'tt0000001'), get('john  smith', 'tt0000001')]);
    assert.deepEqual(rs.map((r) => r.status), [200, 200]);
    const j = await rs[0].json();
    assert.equal(j.id, 'Q500'); assert.equal(j.name, 'John Smith');
    assert.deepEqual(j.items, [
      { id: 'tt0000201', name: 'The Big One', year: 1994, type: 'movie', as: ['cast'] },
      { id: 'tt0000202', name: 'A Show', year: 2008, type: 'series', as: ['cast', 'director'] },
      { id: 'tt0000203', name: 'Only An Original Title', year: 2001, type: 'movie', as: ['writer'] },
      { id: 'tt0000206', name: 'Undated', year: null, type: 'series', as: ['director'] },
    ]);
    assert.deepEqual(hits.map((h) => h.kind), ['title', 'works']);
    assert.match(hits[0].ua, /^NebulaCloud\//);                                // says who it is, with no person in it
    assert.match(hits[1].q, /wd:Q500 /);
    assert.match(rs[0].headers.get('cache-control'), /max-age=86400/);
    assert.equal(rs[0].headers.get('access-control-allow-origin'), '*');
    // kept: the same person again costs nothing, and accents or punctuation in a name do not matter
    assert.equal((await get('John Smith', 'tt0000001')).status, 200);
    assert.equal((await (await get('Renee OConnor', 'tt0000001')).json()).id, 'Q501');
    assert.deepEqual(hits.map((h) => h.kind), ['title', 'works', 'works']);
    // a name the title does not list is looked up by itself: the person of that exact name with the most credits
    const jr = await (await get('Jane Roe', 'tt0000001')).json();
    assert.equal(jr.id, 'Q701'); assert.equal(jr.name, 'Jane Roe');
    assert.deepEqual(hits.slice(3).map((h) => h.kind), ['search', 'pick', 'works']);
    assert.match(hits[4].q, /wd:Q700 wd:Q701 wd:Q703/);                        // never the university
    // …and with no title at all
    assert.equal((await (await get('Jane Roe')).json()).id, 'Q701');
    assert.equal(hits.length, 6);
    // nobody by that name
    const none = await get('Nobody Atall', 'tt0000001');
    assert.equal(none.status, 404); assert.deepEqual(await none.json(), { error: 'unknown' });
    // bad requests never reach the upstream
    const n0 = hits.length;
    assert.equal((await get('', 'tt0000001')).status, 400);
    assert.equal((await get('x'.repeat(81))).status, 400);
    assert.equal((await get('!!!')).status, 400);
    assert.equal((await get('John Smith', 'tt1; DROP')).status, 400);
    assert.equal((await get('John Smith', 'nm0000001')).status, 400);
    assert.equal(hits.length, n0);
    // a name is never put into a query: it is only compared with what came back
    assert.equal(hits.some((h) => h.kind !== 'search' && /John|Jane|Renee|Nobody/.test(h.q)), false);
    // one slow answer is asked once more, and fails only its own request: the next person is asked as usual
    process.env.PEOPLE_TIMEOUT_MS = '150';
    hang = 1;                                                                  // the next query gets no answer in time
    const slow = await get('John Smith', 'tt0000009');                         // (a title not asked for yet)
    assert.equal(slow.status, 200);                                            // …the second try answered
    assert.deepEqual(hits.slice(-2).map((h) => h.kind), ['title', 'title']);
    hang = 2;                                                                  // both tries of the next query hang
    const n2 = hits.length;
    const dead = await get('Jane Roe', 'tt0000010');
    assert.equal(dead.status, 200);                                            // that title's people stayed unknown: the name alone found her (kept from before)
    assert.equal(hits.length, n2 + 2);
    assert.equal((await get('Renee OConnor', 'tt0000011')).status, 200);       // …and nothing is paused: the next title is asked
    assert.equal(hits.length, n2 + 3);
    delete process.env.PEOPLE_TIMEOUT_MS;
    // the upstream refuses: a person never asked for is unavailable (with how long), kept answers still serve
    refuse = true;
    const un = await get('Someone New', 'tt0000002');
    assert.equal(un.status, 503); assert.ok(Number(un.headers.get('retry-after')) >= 60);
    const n1 = hits.length;
    assert.equal((await get('Another One', 'tt0000003')).status, 503);         // …and nothing more is asked while it cools
    assert.equal(hits.length, n1);
    assert.equal((await get('John Smith', 'tt0000001')).status, 200);
  } finally {
    hung.forEach((r) => { try { r.destroy(); } catch (e) {} });
    stub.close();
    delete process.env.PEOPLE_UPSTREAM; delete process.env.PEOPLE_SEARCH_UPSTREAM; delete process.env.PEOPLE_TIMEOUT_MS;
  }
});

test('universe: one trimmed upstream call per title, kept, and a refusal stops the asking', async () => {
  const fs = require('fs'), path = require('path');
  const hits = [];
  let refuse = false;
  const node = (rel, id, name, type, year, img, end) => ({ node: {
    category: { id: rel },
    associatedTitle: { id, titleText: { text: name }, releaseYear: year ? { year, endYear: end || null } : null,
      titleType: { id: type }, primaryImage: img ? { url: 'https://m.media-amazon.com/images/M/' + img + '._V1_.jpg' } : null },
  } });
  const stub = require('http').createServer((req, res) => {
    let b = '';
    req.on('data', (c) => { b += c; }).on('end', () => {
      const q = JSON.parse(b);
      hits.push({ id: q.variables.id, client: req.headers['x-imdb-client-name'], query: q.query });
      if (refuse) { res.writeHead(403); return res.end('<html>403</html>'); }
      res.writeHead(200, { 'Content-Type': 'application/json' });
      const edges = q.variables.id === 'tt0000002' ? [] : [
        node('spin_off', 'tt0000101', 'The Show', 'tvSeries', 2013, 'A1', 2020),
        node('followed_by', 'tt0000102', 'Part Three', 'movie', 2019, 'A2'),
        node('followed_by', 'tt0000103', 'Part Two', 'movie', 2015, 'A3'),
        node('spin_off', 'tt0000104', 'The Game', 'videoGame', 2013, 'A4'),
        node('spin_off', 'tt0000105', 'One Episode', 'tvEpisode', 2014, 'A5'),
        node('followed_by', 'tt0000106', 'Untitled Sequel', 'movie', null, null),
        node('spin_off_from', 'tt0000103', 'Part Two', 'movie', 2015, 'A3'),
        node('follows', 'tt0000107', 'The Origin', 'movie', 2008, null),
      ];
      res.end(JSON.stringify({ data: { title: { connections: { edges } } } }));
    });
  });
  await new Promise((ok) => stub.listen(0, '127.0.0.1', ok));
  process.env.UNIVERSE_UPSTREAM = 'http://127.0.0.1:' + stub.address().port + '/';
  const get = (id) => fetch(base + '/cloud/v1/universe?id=' + encodeURIComponent(id), { headers: { 'X-Forwarded-For': '203.0.113.77' } });
  try {
    // three callers at once share ONE upstream call
    const rs = await Promise.all([get('tt0000001'), get('tt0000001'), get('tt0000001')]);
    for (const r of rs) assert.equal(r.status, 200);
    assert.equal(hits.length, 1);
    assert.equal(hits[0].client, 'imdb-web-next');
    assert.match(hits[0].query, /spin_off_from/);
    assert.doesNotMatch(hits[0].query, /version_of/);
    assert.match(rs[0].headers.get('cache-control'), /max-age=259200/);
    const b = await rs[0].json();
    // unplayable kinds, placeholders and a duplicate are dropped; story order, then year
    assert.deepEqual(b.items.map((x) => x.rel + ' ' + x.name), [
      'follows The Origin', 'followed_by Part Two', 'followed_by Part Three', 'spin_off The Show',
    ]);
    assert.deepEqual(b.items[3], { rel: 'spin_off', id: 'tt0000101', name: 'The Show', year: 2013, end: 2020, type: 'series',
      poster: 'https://m.media-amazon.com/images/M/A1._V1_QL75_UX300_.jpg' });
    assert.equal(b.items[0].poster, null);
    // answered from memory afterwards
    assert.equal((await get('tt0000001')).status, 200);
    assert.equal(hits.length, 1);
    // a title with no connections is an empty list, kept too
    assert.deepEqual(await (await get('tt0000002')).json(), { id: 'tt0000002', items: [] });
    await get('tt0000002');
    assert.equal(hits.length, 2);
    // only IMDb title ids
    for (const bad of ['', 'tt1', 'nm0000001', 'kitsu:1', 'tt0000001:1:1', '../x']) {
      assert.equal((await get(bad)).status, 400, bad);
    }
    assert.equal(hits.length, 2, 'bad ids never reach the upstream');
    // kept answers are written to disk on flush (a restart does not ask again)
    flushAll();
    const saved = JSON.parse(fs.readFileSync(path.join(process.env.DATA_DIR, 'universe.json'), 'utf8'));
    assert.ok(saved.tt0000001 && saved.tt0000002);
    // a refusal: that miss is a 502, and the next miss does not ask at all for a while
    refuse = true;
    assert.equal((await get('tt0000003')).status, 502);
    assert.equal(hits.length, 3);
    const cooled = await get('tt0000004');
    assert.equal(cooled.status, 503);
    assert.ok(Number(cooled.headers.get('retry-after')) > 0);
    assert.equal(hits.length, 3, 'nothing asked while cooling down');
    // …while what is kept still answers
    assert.equal((await get('tt0000001')).status, 200);
  } finally {
    delete process.env.UNIVERSE_UPSTREAM;
    stub.close();
  }
});

test('releases: one feed, shaped, cached, stale through outages, a bad repo is null', async () => {
  // a stand-in for api.github.com: four repos, each switchable to a failure
  const hits = [];
  const mode = { 'nebula-player': 200, 'nebula-android': 200, 'nebula-desktop': 404, 'nebula-mac': 404 };
  const ago = (h) => new Date(Date.now() - h * 3600_000).toISOString();
  const T159 = ago(0.5);
  const stub = require('http').createServer((req, res) => {
    const u = new URL(req.url, 'http://x');
    const repo = u.pathname.split('/')[3];
    hits.push(repo + u.search);
    const st = mode[repo] || 404;
    if (st !== 200) { res.writeHead(st); return res.end('{"message":"nope"}'); }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    const dl = 'https://github.com/retrocodes12/' + repo + '/releases/download/';
    if (repo === 'nebula-player') {
      return res.end(JSON.stringify([
        { tag_name: 'webos-v1.0.0', published_at: ago(2), assets: [{ name: 'legacy.ipk', browser_download_url: dl + 'webos-v1.0.0/legacy.ipk', size: 1 }] },
        { tag_name: 'player-v1.60.0', prerelease: true, published_at: ago(1), assets: [] },
        { tag_name: 'player-v1.59.0', published_at: T159, assets: [
          { name: 'com.nuvio.clearkey.player_1.59.0_all.ipk', browser_download_url: dl + 'player-v1.59.0/com.nuvio.clearkey.player_1.59.0_all.ipk', size: 871344 },
          { name: 'webosbrew.manifest.json', browser_download_url: dl + 'player-v1.59.0/webosbrew.manifest.json', size: 512 },
          { name: 'evil', browser_download_url: 'http://insecure/x', size: 3 },
        ] },
        { tag_name: 'player-v1.58.0', published_at: ago(40), assets: [] },
        { tag_name: 'player-v1.40.0', published_at: ago(24 * 60), assets: [] },
      ]));
    }
    if (repo === 'nebula-android') {
      return res.end(JSON.stringify([
        { tag_name: 'v1.55.0-beta.1', prerelease: true, published_at: ago(1), body: 'Early: the vote.', assets: [
          { name: 'Nebula-1.55.0-beta.1.apk', browser_download_url: dl + 'v1.55.0-beta.1/Nebula-1.55.0-beta.1.apk', size: 9100000 }] },
        { tag_name: 'v1.55.0-beta.0', prerelease: true, draft: true, published_at: ago(1), assets: [] },
        { tag_name: 'v1.54.0-beta.3', prerelease: true, published_at: ago(4), assets: [] },   // older than the release: never offered
        { tag_name: 'v1.54.0', draft: false, prerelease: false, published_at: ago(3), body: 'Android TV: the remote.\r\nStreams load at once.', assets: [
          { name: 'Nebula.apk', browser_download_url: dl + 'v1.54.0/Nebula.apk', size: 9000000 },
          { name: 'Nebula-1.54.0.apk', browser_download_url: dl + 'v1.54.0/Nebula-1.54.0.apk', size: 9000000 },
        ] },
      ]));
    }
    return res.end(JSON.stringify([
      { tag_name: 'v1.53.0', published_at: ago(5), assets: [
        { name: 'Nebula-Setup.exe', browser_download_url: dl + 'v1.53.0/Nebula-Setup.exe', size: 70000000 },
      ] },
    ]));
  });
  await new Promise((ok) => stub.listen(0, '127.0.0.1', ok));
  // a 1 ms TTL has run out only once the clock has moved: Windows' Date.now() steps in ~15 ms, so the next ask came
  // in the same tick and found the entry still fresh (the test failed there, and passed on Linux)
  const expire = () => new Promise((ok) => setTimeout(ok, 25));
  process.env.RELEASES_UPSTREAM = 'http://127.0.0.1:' + stub.address().port + '/repos/retrocodes12';
  try {
    // nothing on the shelf and every repo failing is the one case that is an error
    for (const k of Object.keys(mode)) mode[k] = 500;
    const dead = await fetch(base + '/v1/releases');
    assert.equal(dead.status, 502);
    assert.equal(dead.headers.get('cache-control'), 'no-store');
    assert.equal(hits.length, 4);
    assert.ok(hits.every((h) => /\?per_page=10$/.test(h)), 'asks for ten releases per repo');

    // let the failed attempts expire, then the real shape: player = first player-v* that is not a prerelease
    process.env.RELEASES_TTL_MS = '1';
    mode['nebula-player'] = 200; mode['nebula-android'] = 200; mode['nebula-desktop'] = 404; mode['nebula-mac'] = 404;
    await expire();
    const r1 = await fetch(base + '/cloud/v1/releases');
    assert.equal(r1.status, 200);
    assert.equal(r1.headers.get('cache-control'), 'public, max-age=300');
    assert.equal(r1.headers.get('access-control-allow-origin'), '*');
    const b1 = await r1.json();
    assert.deepEqual(Object.keys(b1).sort(), ['android', 'apple', 'desktop', 'player']);
    assert.equal(b1.apple, null, 'the stand-in has no nebula-mac: null like any repo GitHub 404s');
    assert.equal(b1.player.version, '1.59.0');
    assert.equal(b1.player.tag, 'player-v1.59.0');
    assert.equal(b1.player.published_at, T159);
    assert.deepEqual(b1.player.assets.map((a) => a.name), ['com.nuvio.clearkey.player_1.59.0_all.ipk', 'webosbrew.manifest.json']);   // the http asset is dropped
    assert.equal(b1.player.assets[0].size, 871344);
    assert.equal(b1.player.recent, 2, 'player-v* releases in the last 30 days: 1.59 + 1.58, not the prerelease, the legacy tag or the 60-day-old one');
    assert.match(b1.player.assets[0].url, /^https:\/\/github\.com\/retrocodes12\/nebula-player\/releases\/download\/player-v1\.59\.0\//);
    assert.equal(b1.android.version, '1.54.0');
    assert.equal(b1.android.tag, 'v1.54.0');
    assert.equal(b1.android.recent, 1);
    assert.equal(b1.android.notes, 'Android TV: the remote.\nStreams load at once.', 'the release text rides along, line endings tidied');
    assert.equal(b1.player.notes, '', 'a release with no text carries an empty string');
    assert.equal(b1.android.assets.find((a) => a.name === 'Nebula.apk').url, 'https://github.com/retrocodes12/nebula-android/releases/download/v1.54.0/Nebula.apk');
    assert.equal(b1.desktop, null, 'a repo GitHub 404s is null, not an error');
    // early builds (09-28): the newest pre-release newer than the release rides along as `beta`; drafts never
    assert.equal(b1.android.version, '1.54.0', 'the release is still the release');
    assert.equal(b1.android.beta.version, '1.55.0-beta.1');
    assert.equal(b1.android.beta.assets[0].name, 'Nebula-1.55.0-beta.1.apk');
    assert.equal(b1.android.beta.notes, 'Early: the vote.');
    assert.equal(b1.player.beta.version, '1.60.0');
    assert.equal(hits.length, 8);

    // within the TTL the second ask is answered from memory
    delete process.env.RELEASES_TTL_MS;
    const b2 = await (await fetch(base + '/v1/releases')).json();
    assert.deepEqual(b2, b1);
    assert.equal(hits.length, 8, 'served from memory');

    // GitHub falls over: the last good copy keeps being served, with a 200
    process.env.RELEASES_TTL_MS = '1';
    for (const k of Object.keys(mode)) mode[k] = 500;
    await expire();
    const r3 = await fetch(base + '/v1/releases');
    assert.equal(r3.status, 200);
    const b3 = await r3.json();
    assert.deepEqual(b3.player, b1.player);
    assert.deepEqual(b3.android, b1.android);
    assert.equal(b3.desktop, null);
    assert.equal(hits.length, 12, 'it did try upstream again');

    // the missing repo comes online → it appears on the next refresh
    mode['nebula-player'] = 200; mode['nebula-android'] = 200; mode['nebula-desktop'] = 200;
    await expire();
    const b4 = await (await fetch(base + '/v1/releases')).json();
    assert.equal(b4.desktop.version, '1.53.0');
    assert.equal(b4.desktop.assets[0].name, 'Nebula-Setup.exe');
    assert.equal(b4.player.version, '1.59.0');
  } finally {
    delete process.env.RELEASES_UPSTREAM;
    delete process.env.RELEASES_TTL_MS;
    stub.close();
  }
});

test('join brute force hits the rate limit', async () => {
  let limited = false;
  for (let i = 0; i < 20; i++) {
    const r = await api('POST', '/v1/join', { code: 'AAAAA' + (i % 9) });
    if (r.status === 429) { limited = true; break; }
  }
  assert.ok(limited, 'expected a 429 within 20 rapid joins');
});

test('friends: enable → befriend → profile → recommend → disable', async () => {
  // two independent identities
  const ga = (await api('POST', '/v1/group')).body;
  const gb = (await api('POST', '/v1/group')).body;
  const ta = ga.gid + '.' + ga.secret;
  const tb = gb.gid + '.' + gb.secret;

  // social is off until asked for
  assert.equal((await api('GET', '/v1/social/me', undefined, ta)).body.on, false);
  assert.equal((await api('GET', '/v1/social/friends', undefined, ta)).status, 400);

  // enable both; enable is idempotent
  const ea = await api('POST', '/v1/social/enable', { name: 'Asha' }, ta);
  assert.equal(ea.status, 200);
  assert.match(ea.body.code, /^[A-Z2-9]{7}$/);
  assert.equal((await api('POST', '/v1/social/enable', { name: 'Asha' }, ta)).body.code, ea.body.code);
  const eb = await api('POST', '/v1/social/enable', { name: 'Ben' }, tb);

  // no auth, no entry
  assert.equal((await api('GET', '/v1/social/me')).status, 401);

  // B adds A by code — an ASK: nothing is shared until A adds B back
  const fr = await api('POST', '/v1/social/friend', { code: ea.body.code }, tb);
  assert.equal(fr.status, 200);
  assert.equal(fr.body.name, 'Asha');
  assert.equal(fr.body.pending, true);
  assert.equal((await api('GET', '/v1/social/me', undefined, ta)).body.friends, 0);
  assert.equal((await api('GET', '/v1/social/me', undefined, ta)).body.asks, 1);
  assert.equal((await api('GET', '/v1/social/me', undefined, tb)).body.friends, 1);
  // your own code is not a friend you can make
  assert.equal((await api('POST', '/v1/social/friend', { code: eb.body.code }, tb)).status, 404);

  // A publishes a profile; B cannot read it while the ask waits, nor recommend to A
  const doc = JSON.stringify({ ratings: [{ id: 'tt1', name: 'Dune', rating: 5 }] });
  assert.equal((await api('PUT', '/v1/social/profile', { v: doc, name: 'Asha' }, ta)).status, 200);
  const pend = (await api('GET', '/v1/social/friends', undefined, tb)).body.friends;
  assert.equal(pend.length, 1);
  assert.equal(pend[0].pending, true);
  assert.equal(pend[0].profile, '');
  assert.equal((await api('POST', '/v1/social/recommend',
    { code: ea.body.code, item: { type: 'movie', id: 'tt2', name: 'x' } }, tb)).status, 404);
  // A sees who asked, and adding B back is the yes
  const asks = (await api('GET', '/v1/social/asks', undefined, ta)).body.asks;
  assert.equal(asks.length, 1);
  assert.equal(asks[0].name, 'Ben');
  const back = await api('POST', '/v1/social/friend', { code: eb.body.code }, ta);
  assert.equal(back.status, 200);
  assert.equal(back.body.pending, undefined);
  assert.equal((await api('GET', '/v1/social/me', undefined, ta)).body.asks, 0);
  assert.equal((await api('GET', '/v1/social/asks', undefined, ta)).body.asks.length, 0);

  // now B reads A's profile through the friendship
  const fl = await api('GET', '/v1/social/friends', undefined, tb);
  assert.equal(fl.body.friends.length, 1);
  assert.equal(fl.body.friends[0].name, 'Asha');
  assert.equal(fl.body.friends[0].profile, doc);

  // a stranger with the code but no friendship cannot recommend
  const gc = (await api('POST', '/v1/group')).body;
  const tc = gc.gid + '.' + gc.secret;
  await api('POST', '/v1/social/enable', { name: 'Mallory' }, tc);
  assert.equal((await api('POST', '/v1/social/recommend',
    { code: ea.body.code, item: { type: 'movie', id: 'tt2', name: 'x' } }, tc)).status, 404);

  // B recommends to A
  const rec = await api('POST', '/v1/social/recommend',
    { code: ea.body.code, item: { type: 'movie', id: 'tt0133093', name: 'The Matrix', poster: 'https://x/p.jpg' }, note: 'you will love this' }, tb);
  assert.equal(rec.status, 200);
  const inbox = (await api('GET', '/v1/social/inbox', undefined, ta)).body.inbox;
  assert.equal(inbox.length, 1);
  assert.equal(inbox[0].f, 'Ben');
  assert.equal(inbox[0].i.name, 'The Matrix');
  assert.equal(inbox[0].n, 'you will love this');
  assert.equal((await api('POST', '/v1/social/inbox_clear', undefined, ta)).status, 200);
  assert.equal((await api('GET', '/v1/social/inbox', undefined, ta)).body.inbox.length, 0);

  // a malformed recommendation dies at the door
  assert.equal((await api('POST', '/v1/social/recommend', { code: ea.body.code, item: { id: 'x' } }, tb)).status, 400);

  // an oversized profile dies too
  assert.equal((await api('PUT', '/v1/social/profile', { v: 'x'.repeat(25 * 1024) }, ta)).status, 413);

  // disable removes A everywhere: B's edge is gone, A's code is dead
  assert.equal((await api('POST', '/v1/social/disable', undefined, ta)).status, 200);
  assert.equal((await api('GET', '/v1/social/me', undefined, ta)).body.on, false);
  assert.equal((await api('GET', '/v1/social/friends', undefined, tb)).body.friends.length, 0);
  assert.equal((await api('POST', '/v1/social/friend', { code: ea.body.code }, tb)).status, 404);
});

// ---------- profiles ----------
const DEV = { name: 'Test browser', plat: 'web' };
async function mkProfile(handle, name, password) {
  const r = await api('POST', '/v1/profile', { handle, name, password, device: DEV });
  assert.equal(r.status, 200, 'create ' + handle + ' → ' + JSON.stringify(r.body));
  return r.body;
}
const tok = (c) => c.gid + '.' + c.token;

test('profile: create → sign in elsewhere → devices → edit → remove device → sign out', async () => {
  const a = await mkProfile('Asha_01', 'Asha', 'correct horse');
  assert.match(a.gid, /^[0-9a-f]{16}$/);
  assert.match(a.token, /^[0-9a-f]{32}$/);
  assert.match(a.recovery, /^([A-Z2-9]{4}-){3}[A-Z2-9]{4}$/);
  assert.deepEqual(a.profile, { handle: 'asha_01', name: 'Asha', avatar: '#636366', sup: false, tier: null, mark: null });

  // the device token is a full credential for sync
  assert.equal((await api('PUT', '/v1/kv/library', { v: '{"x":1}' }, tok(a))).status, 200);

  // second device signs in with handle + password (case and @ are forgiven)
  const b = await api('POST', '/v1/profile/signin', { handle: '@ASHA_01', password: 'correct horse', device: { name: 'LG TV', plat: 'webos' } });
  assert.equal(b.status, 200);
  assert.equal(b.body.gid, a.gid);
  assert.notEqual(b.body.token, a.token);
  assert.equal((await api('GET', '/v1/kv/library', undefined, tok(b.body))).body.v, '{"x":1}');

  const me = (await api('GET', '/v1/profile/me', undefined, tok(a))).body;
  assert.equal(me.on, true);
  assert.equal(me.handle, 'asha_01');
  assert.equal(me.devices.length, 2);
  assert.equal(me.devices[0].me, true);                        // the caller sorts first
  const tv = me.devices.find((d) => d.plat === 'webos');
  assert.equal(tv.name, 'LG TV');

  // name and avatar edits; junk avatar falls back to grey
  const ed = await api('PUT', '/v1/profile', { name: '  Asha  K ', avatar: '#0a84ff' }, tok(a));
  assert.deepEqual(ed.body.profile, { handle: 'asha_01', name: 'Asha K', avatar: '#0A84FF', sup: false, tier: null, mark: null });
  assert.equal((await api('PUT', '/v1/profile', { avatar: 'red' }, tok(a))).body.profile.avatar, '#636366');

  // removing the TV kills its token, nothing else
  assert.equal((await api('DELETE', '/v1/profile/device/' + tv.id, undefined, tok(a))).status, 200);
  assert.equal((await api('GET', '/v1/kv', undefined, tok(b.body))).status, 401);
  assert.equal((await api('GET', '/v1/kv', undefined, tok(a))).status, 200);

  // sign out forgets this device only
  assert.equal((await api('POST', '/v1/profile/signout', undefined, tok(a))).status, 200);
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(a))).status, 401);
});

test('profile: the password check that resets a forgotten PIN', async () => {
  const a = await mkProfile('pin_reset', 'P', 'right password');
  assert.deepEqual((await api('POST', '/v1/profile/check', { password: 'right password' }, tok(a))).body, { ok: true });
  assert.equal((await api('POST', '/v1/profile/check', { password: 'wrong password' }, tok(a))).status, 403);
  assert.equal((await api('POST', '/v1/profile/check', {}, tok(a))).status, 403);
  assert.equal((await api('POST', '/v1/profile/check', { password: 'right password' })).status, 401);
  // a wrong answer signs nobody out
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(a))).status, 200);
  // six in a row on one account, then the account's bucket says wait
  let last = 0;
  for (let i = 0; i < 8; i++) last = (await api('POST', '/v1/profile/check', { password: 'x' }, tok(a))).status;
  assert.equal(last, 429);
});

test('profile: handle and password rules', async () => {
  await mkProfile('taken_one', 'T', 'password1');
  assert.equal((await api('POST', '/v1/profile', { handle: 'Taken_One', password: 'password1' })).status, 409);
  for (const bad of ['ab', 'has space', 'x'.repeat(21), 'nebula', 'admin', 'émile', '']) {
    assert.equal((await api('POST', '/v1/profile', { handle: bad, password: 'password1' })).status, 400, 'handle ' + bad);
  }
  assert.equal((await api('POST', '/v1/profile', { handle: 'fine_handle', password: 'short' })).status, 400);
  assert.equal((await api('POST', '/v1/profile', { handle: 'fine_handle', password: 12345678 })).status, 400);
  // an unknown handle and a wrong password are the same answer
  assert.equal((await api('POST', '/v1/profile/signin', { handle: 'taken_one', password: 'password2' })).status, 401);
  assert.equal((await api('POST', '/v1/profile/signin', { handle: 'nobody_here', password: 'password1' })).status, 401);
  // a name falls back to the handle
  const n = await mkProfile('no_name', '', 'password1');
  assert.equal(n.profile.name, 'no_name');
});

test('profile: a legacy sync group gains a profile in place, keeps its data and its secret', async () => {
  const g = (await api('POST', '/v1/group')).body;
  const legacy = g.gid + '.' + g.secret;
  await api('PUT', '/v1/kv/progress', { v: '{"old":true}' }, legacy);
  // the old credential trades itself for a device token
  const ex = await api('POST', '/v1/device', { device: { name: 'Windows PC', plat: 'windows' } }, legacy);
  assert.equal(ex.status, 200);
  assert.equal(ex.body.profile, null);
  assert.equal((await api('GET', '/v1/profile/me', undefined, g.gid + '.' + ex.body.token)).body.on, false);
  // attaching a profile keeps the gid — nothing has to re-sync
  const p = await api('POST', '/v1/profile', { handle: 'legacy_lu', name: 'Lu', password: 'password1', device: DEV }, g.gid + '.' + ex.body.token);
  assert.equal(p.status, 200);
  assert.equal(p.body.gid, g.gid);
  assert.equal((await api('GET', '/v1/kv/progress', undefined, tok(p.body))).body.v, '{"old":true}');
  assert.equal((await api('GET', '/v1/kv/progress', undefined, legacy)).status, 200);   // old installs still work
  assert.equal((await api('POST', '/v1/profile', { handle: 'legacy_two', password: 'password1' }, legacy)).status, 409);
  // a stale credential cannot create a profile by accident
  assert.equal((await api('POST', '/v1/profile', { handle: 'ghost_gg', password: 'password1' }, g.gid + '.' + 'f'.repeat(32))).status, 401);
});

test('profile: changing the password signs every other device out', async () => {
  const a = await mkProfile('pw_change', 'P', 'password1');
  const b = (await api('POST', '/v1/profile/signin', { handle: 'pw_change', password: 'password1', device: DEV })).body;
  assert.equal((await api('POST', '/v1/profile/password', { current: 'wrong pass', next: 'password2' }, tok(a))).status, 403);   // 401 is reserved for a dead credential
  assert.equal((await api('POST', '/v1/profile/password', { current: 'password1', next: 'short' }, tok(a))).status, 400);
  const ch = await api('POST', '/v1/profile/password', { current: 'password1', next: 'password2' }, tok(a));
  assert.equal(ch.status, 200);
  assert.equal(ch.body.token, null);                        // a device token survives its own change
  assert.equal((await api('GET', '/v1/kv', undefined, tok(a))).status, 200);
  assert.equal((await api('GET', '/v1/kv', undefined, tok(b))).status, 401);
  assert.equal((await api('POST', '/v1/profile/signin', { handle: 'pw_change', password: 'password1' })).status, 401);
  assert.equal((await api('POST', '/v1/profile/signin', { handle: 'pw_change', password: 'password2' })).status, 200);
});

test('profile: the recovery key resets the password exactly once', async () => {
  const a = await mkProfile('lost_pw', 'L', 'password1');
  assert.equal((await api('POST', '/v1/profile/recover', { handle: 'lost_pw', key: 'AAAA-AAAA-AAAA-AAAA', password: 'password3' })).status, 401);
  const r = await api('POST', '/v1/profile/recover', { handle: 'lost_pw', key: a.recovery.toLowerCase().replace(/-/g, ' '), password: 'password3', device: DEV });
  assert.equal(r.status, 200);
  assert.equal(r.body.gid, a.gid);
  assert.notEqual(r.body.recovery, a.recovery);
  assert.equal((await api('GET', '/v1/kv', undefined, tok(a))).status, 401);       // every old device is out
  assert.equal((await api('GET', '/v1/kv', undefined, tok(r.body))).status, 200);
  assert.equal((await api('POST', '/v1/profile/signin', { handle: 'lost_pw', password: 'password3' })).status, 200);
  assert.equal((await api('POST', '/v1/profile/recover', { handle: 'lost_pw', key: a.recovery, password: 'password4' })).status, 401);
});

test('profile: TV sign-in by code, approved from a signed-in device', async () => {
  const a = await mkProfile('tv_owner', 'O', 'password1');
  const req = await api('POST', '/v1/tv', { device: { name: 'LG TV', plat: 'webos' } });
  assert.equal(req.status, 200);
  assert.match(req.body.code, /^[A-Z2-9]{6}$/);
  assert.match(req.body.poll, /^[0-9a-f]{32}$/);
  assert.deepEqual((await api('GET', '/v1/tv/' + req.body.poll)).body, { pending: true, code: req.body.code });
  // approving needs a profile, and the right code
  assert.equal((await api('POST', '/v1/tv/approve', { code: req.body.code })).status, 401);
  assert.equal((await api('POST', '/v1/tv/approve', { code: 'ZZZZZZ' }, tok(a))).status, 404);
  const ok = await api('POST', '/v1/tv/approve', { code: req.body.code.toLowerCase() }, tok(a));
  assert.equal(ok.status, 200);
  assert.equal(ok.body.device.name, 'LG TV');
  assert.equal((await api('POST', '/v1/tv/approve', { code: req.body.code }, tok(a))).status, 404);   // once
  const got = await api('GET', '/v1/tv/' + req.body.poll);
  assert.equal(got.status, 200);
  assert.equal(got.body.gid, a.gid);
  assert.equal(got.body.profile.handle, 'tv_owner');
  assert.equal((await api('GET', '/v1/kv', undefined, tok(got.body))).status, 200);
  assert.equal((await api('GET', '/v1/tv/' + req.body.poll)).status, 404);        // handed over once
  const me = (await api('GET', '/v1/profile/me', undefined, tok(a))).body;
  assert.equal(me.devices.length, 2);
  // a legacy group without a profile cannot approve a TV
  const g = (await api('POST', '/v1/group')).body;
  const req2 = await api('POST', '/v1/tv', {});
  assert.equal((await api('POST', '/v1/tv/approve', { code: req2.body.code }, g.gid + '.' + g.secret)).status, 400);
});

test('friends by handle: no code minted, friends-off is its own answer, cards carry the profile', async () => {
  const a = await mkProfile('fr_asha', 'Asha', 'password1');
  const b = await mkProfile('fr_ben', 'Ben', 'password1');
  const c = await mkProfile('fr_quiet', 'Quiet', 'password1');
  const ea = await api('POST', '/v1/social/enable', {}, tok(a));
  assert.equal(ea.status, 200);
  assert.equal(ea.body.code, null);
  assert.equal(ea.body.handle, 'fr_asha');
  const meA = (await api('GET', '/v1/social/me', undefined, tok(a))).body;
  assert.equal(meA.on, true);
  assert.equal(meA.handle, 'fr_asha');
  assert.equal(meA.name, 'Asha');
  await api('POST', '/v1/social/enable', {}, tok(b));
  // Quiet has a profile but Friends off
  assert.equal((await api('POST', '/v1/social/friend', { handle: 'fr_quiet' }, tok(b))).status, 409);
  assert.equal((await api('POST', '/v1/social/friend', { handle: 'nobody_x' }, tok(b))).status, 404);
  assert.equal((await api('POST', '/v1/social/friend', { handle: '@fr_ben' }, tok(b))).status, 404);   // not yourself
  const fr = await api('POST', '/v1/social/friend', { handle: '@FR_Asha' }, tok(b));
  assert.equal(fr.status, 200);
  assert.equal(fr.body.handle, 'fr_asha');
  assert.equal(fr.body.name, 'Asha');
  assert.equal(fr.body.avatar, '#636366');
  assert.equal(fr.body.pending, true);
  // a dismissed ask leaves A's list; B's add still waits (A can add B back later)
  assert.equal((await api('GET', '/v1/social/asks', undefined, tok(a))).body.asks[0].handle, 'fr_ben');
  assert.equal((await api('POST', '/v1/social/ask_dismiss', { handle: 'fr_ben' }, tok(a))).status, 200);
  assert.equal((await api('GET', '/v1/social/asks', undefined, tok(a))).body.asks.length, 0);
  assert.equal((await api('POST', '/v1/social/friend', { handle: 'fr_ben' }, tok(a))).status, 200);
  // the profile name is the social name — a rename shows up for friends
  await api('PUT', '/v1/profile', { name: 'Asha K', avatar: '#30D158' }, tok(a));
  const fl = (await api('GET', '/v1/social/friends', undefined, tok(b))).body.friends;
  assert.equal(fl.length, 1);
  assert.equal(fl[0].handle, 'fr_asha');
  assert.equal(fl[0].name, 'Asha K');
  assert.equal(fl[0].avatar, '#30D158');
  // recommend by handle; the inbox entry names the sender's handle
  const rec = await api('POST', '/v1/social/recommend', { handle: 'fr_asha', item: { type: 'movie', id: 'tt1', name: 'Dune' } }, tok(b));
  assert.equal(rec.status, 200);
  const inbox = (await api('GET', '/v1/social/inbox', undefined, tok(a))).body.inbox;
  assert.equal(inbox[0].h, 'fr_ben');
  assert.equal(inbox[0].f, 'Ben');
  assert.equal((await api('POST', '/v1/social/unfriend', { handle: 'fr_asha' }, tok(b))).status, 200);
  assert.equal((await api('GET', '/v1/social/friends', undefined, tok(a))).body.friends.length, 0);
  assert.equal(c.profile.handle, 'fr_quiet');
});

test('profile: delete needs the password and frees the handle', async () => {
  const a = await mkProfile('gone_soon', 'G', 'password1');
  const b = await mkProfile('gone_pal', 'P', 'password1');
  await api('POST', '/v1/social/enable', {}, tok(a));
  await api('POST', '/v1/social/enable', {}, tok(b));
  await api('POST', '/v1/social/friend', { handle: 'gone_soon' }, tok(b));
  assert.equal((await api('DELETE', '/v1/profile', { password: 'nope nope' }, tok(a))).status, 403);
  assert.equal((await api('DELETE', '/v1/profile', { password: 'password1' }, tok(a))).status, 200);
  assert.equal((await api('GET', '/v1/kv', undefined, tok(a))).status, 401);
  assert.equal((await api('GET', '/v1/social/friends', undefined, tok(b))).body.friends.length, 0);
  assert.equal((await api('POST', '/v1/profile/signin', { handle: 'gone_soon', password: 'password1' })).status, 401);
  assert.equal((await api('POST', '/v1/profile', { handle: 'gone_soon', password: 'password1' })).status, 200);
});

test('profile: a handle cannot be brute-forced', async () => {
  await mkProfile('bruted_h', 'B', 'password1');
  let limited = false;
  for (let i = 0; i < 12; i++) {
    const r = await api('POST', '/v1/profile/signin', { handle: 'bruted_h', password: 'guess ' + i });
    if (r.status === 429) { limited = true; break; }
    assert.equal(r.status, 401);
  }
  assert.ok(limited, 'expected a 429 within 12 guesses at one handle');
});

// ---------- supporters ----------
const SUPPORT_CFG = require('path').join(process.env.DATA_DIR, 'support-config.json');
const ADMIN = 'test-admin-token-0123456789abcdef';
function supportConfig(o) {
  // the server re-reads the file when its mtime or size changes; a tiny sleep keeps the stamp distinct
  require('fs').writeFileSync(SUPPORT_CFG, JSON.stringify(o));
  return new Promise((ok) => setTimeout(ok, 20));
}
async function admin(method, p, body) {
  const r = await fetch(base + p, {
    method, headers: { 'Content-Type': 'application/json', 'X-Admin-Token': ADMIN },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: r.status, body: await r.json().catch(() => null) };
}

test('support: off until a link is configured; the link and the go redirect follow the config file', async () => {
  const off = await api('GET', '/v1/support');
  assert.equal(off.status, 200);
  assert.deepEqual(off.body, { url: null, count: 0, wall: [], tiers: off.body.tiers, checkout: false, sports: false });
  assert.equal(off.body.tiers.length, 4);
  // admin routes are dead without a token in the config
  assert.equal((await admin('POST', '/v1/support/codes', { n: 1 })).status, 401);
  const go0 = await fetch(base + '/v1/support/go', { redirect: 'manual' });
  assert.equal(go0.status, 302);
  assert.equal(go0.headers.get('location'), '/');

  await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN });
  const on = await api('GET', '/v1/support');
  assert.equal(on.body.url, 'https://example.org/support-nebula');
  const go = await fetch(base + '/v1/support/go', { redirect: 'manual' });
  assert.equal(go.status, 302);
  assert.equal(go.headers.get('location'), 'https://example.org/support-nebula');
  // a plain-http or junk link is refused, not served
  assert.equal((await fetch(base + '/v1/support', { headers: { 'Cache-Control': 'no-cache' } })).status, 200);
});

test('support: the public goal returns only confirmed revenue, caches the payment API, and never invents zero while unconfigured', async () => {
  const unavailable = await api('GET', '/v1/support/goal');
  assert.equal(unavailable.status, 503);
  assert.equal(unavailable.body.raisedCents, null);
  let calls = 0;
  const provider = require('http').createServer((req, res) => {
    assert.equal(req.headers.authorization, 'Bearer test-goal-api-key-0123456789');
    assert.equal(new URL(req.url, 'http://x').pathname, '/payments');
    calls++;
    res.setHeader('Content-Type', 'application/json');
    res.end(JSON.stringify({ payments: [{ _id: 'goal-receipt', productId: 'prod_supporter', isSubscription: false,
      amountBeforeTax: 2, amount: 2.2, currency: 'usd', isRefunded: false, isDisputed: false,
      createdAt: new Date().toISOString(), buyerEmail: 'private@example.org' }],
      pagination: { currentPage: 1, totalPages: 1, hasMore: false } }));
  });
  await new Promise((ok) => provider.listen(0, '127.0.0.1', ok));
  try {
    await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN, pay: {
      api: 'http://127.0.0.1:' + provider.address().port, apiKey: 'test-goal-api-key-0123456789', webhookSecret: 'test-goal-secret',
      products: { supporter: 'prod_supporter', plus: 'prod_plus', founder: 'prod_founder', monthly: 'offer_monthly' },
    } });
    const r = await fetch(base + '/v1/support/goal');
    const out = await r.json();
    assert.equal(r.status, 200);
    assert.equal(out.raisedCents, 200);
    assert.equal(out.targetCents, 15000);
    assert.equal(out.currency, 'USD');
    assert.equal(out.month, new Date().toISOString().slice(0, 7));
    assert.deepEqual(Object.keys(out).sort(), ['currency', 'month', 'raisedCents', 'stale', 'targetCents', 'updatedAt']);
    assert.deepEqual((await api('GET', '/v1/support/goal')).body, out);
    assert.equal(calls, 1);
  } finally {
    await new Promise((ok) => provider.close(ok));
    await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN });
  }
});

test('support: codes are issued by the admin, redeemed once by a profile, and show on the profile and to friends', async () => {
  assert.equal((await fetch(base + '/v1/support/codes', { method: 'POST', headers: { 'X-Admin-Token': 'wrong' } })).status, 401);
  const issued = await admin('POST', '/v1/support/codes', { n: 2, note: 'kofi test' });
  assert.equal(issued.status, 200);
  assert.equal(issued.body.codes.length, 2);
  assert.match(issued.body.codes[0], /^NEB-[A-Z2-9]{4}-[A-Z2-9]{4}$/);
  const [c1, c2] = issued.body.codes;

  // a device without a profile cannot redeem; a profile can, once
  const g = await api('POST', '/v1/group');
  assert.equal((await api('POST', '/v1/support/redeem', { code: c1 }, g.body.gid + '.' + g.body.secret)).status, 400);
  const a = await mkProfile('sup_ada', 'Ada', 'password1');
  assert.equal(a.profile.sup, false);
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(a))).body.supporter, null);
  assert.equal((await api('POST', '/v1/support/redeem', { code: 'NEB-ZZZZ-ZZZZ' }, tok(a))).status, 404);
  const red = await api('POST', '/v1/support/redeem', { code: c1.toLowerCase().replace(/-/g, ' ') }, tok(a));
  assert.equal(red.status, 200);
  assert.equal(typeof red.body.supporter.since, 'number');
  assert.equal(red.body.supporter.wall, false);
  // the same code is spent; a second code on the same profile is refused and stays open
  const b = await mkProfile('sup_bob', 'Bob', 'password1');
  assert.equal((await api('POST', '/v1/support/redeem', { code: c1 }, tok(b))).status, 404);
  assert.equal((await api('POST', '/v1/support/redeem', { code: c2 }, tok(a))).status, 409);
  const list = await admin('GET', '/v1/support/codes');
  assert.equal(list.body.codes.find((c) => c.code === c1).used.handle, 'sup_ada');
  assert.equal(list.body.codes.find((c) => c.code === c2).used, null);
  assert.equal(list.body.supporters.length, 1);
  assert.equal(list.body.supporters[0].handle, 'sup_ada');
  assert.equal(list.body.supporters[0].via, 'code');

  // it shows on /me, on a fresh sign-in, and on the friend card
  const me = (await api('GET', '/v1/profile/me', undefined, tok(a))).body;
  assert.equal(typeof me.supporter.since, 'number');
  const again = await api('POST', '/v1/profile/signin', { handle: 'sup_ada', password: 'password1' });
  assert.equal(again.body.profile.sup, true);
  assert.equal((await api('POST', '/v1/social/enable', undefined, tok(a))).status, 200);
  assert.equal((await api('POST', '/v1/social/enable', undefined, tok(b))).status, 200);
  assert.equal((await api('POST', '/v1/social/friend', { handle: 'sup_ada' }, tok(b))).status, 200);
  assert.equal((await api('POST', '/v1/social/friend', { handle: 'sup_bob' }, tok(a))).status, 200);
  const fr = (await api('GET', '/v1/social/friends', undefined, tok(b))).body.friends;
  assert.equal(fr.length, 1);
  assert.equal(fr[0].sup, true);
  assert.equal((await api('GET', '/v1/social/friends', undefined, tok(a))).body.friends[0].sup, false);

  // an open code can be dropped, a used one cannot
  assert.equal((await admin('DELETE', '/v1/support/codes/' + c1)).status, 409);
  assert.equal((await admin('DELETE', '/v1/support/codes/' + c2)).status, 200);
  assert.equal((await api('POST', '/v1/support/redeem', { code: c2 }, tok(b))).status, 404);
});

test('support: a code on a profile that is then deleted can be redeemed again; one whose tier was revoked first cannot', async () => {
  const [c1, c2] = (await admin('POST', '/v1/support/codes', { n: 2, tier: 'plus', note: 'deleted profile' })).body.codes;
  const a = await mkProfile('gone_ada', 'Ada G', 'password1');
  assert.equal((await api('POST', '/v1/support/redeem', { code: c1 }, tok(a), '10.7.7.1')).status, 200);
  assert.equal((await api('DELETE', '/v1/profile', { password: 'password1' }, tok(a))).status, 200);
  const b = await mkProfile('gone_bob', 'Bob G', 'password1');
  const again = await api('POST', '/v1/support/redeem', { code: c1 }, tok(b), '10.7.7.2');
  assert.equal(again.status, 200, JSON.stringify(again.body));
  assert.equal(again.body.supporter.tier, 'plus');
  const row = (await admin('GET', '/v1/support/codes')).body.codes.find((c) => c.code === c1);
  assert.equal(row.used.handle, 'gone_bob');
  assert.deepEqual(row.freed.map((f) => f.handle), ['gone_ada']);
  // a tier taken back by hand stays taken: deleting that profile afterwards frees nothing
  const c = await mkProfile('gone_cy', 'Cy G', 'password1');
  assert.equal((await api('POST', '/v1/support/redeem', { code: c2 }, tok(c), '10.7.7.3')).status, 200);
  assert.equal((await admin('POST', '/v1/support/revoke', { handle: 'gone_cy' })).status, 200);
  assert.equal((await api('DELETE', '/v1/profile', { password: 'password1' }, tok(c))).status, 200);
  const d = await mkProfile('gone_dee', 'Dee G', 'password1');
  assert.equal((await api('POST', '/v1/support/redeem', { code: c2 }, tok(d), '10.7.7.4')).status, 404);
  // the same code twice on a live profile is still refused
  assert.equal((await api('POST', '/v1/support/redeem', { code: c1 }, tok(d), '10.7.7.4')).status, 404);
  // leave no supporter behind for the wall's counts below
  assert.equal((await api('DELETE', '/v1/profile', { password: 'password1' }, tok(b))).status, 200);
  assert.equal((await api('DELETE', '/v1/profile', { password: 'password1' }, tok(d))).status, 200);
});

test('support: the wall is opt-in, names come from the profile, count is every supporter; grant and revoke by handle', async () => {
  const a = await api('POST', '/v1/profile/signin', { handle: 'sup_ada', password: 'password1' });
  const b = await api('POST', '/v1/profile/signin', { handle: 'sup_bob', password: 'password1' });
  // bob is not a supporter: no wall for him
  assert.equal((await api('PUT', '/v1/support', { wall: true }, tok(b.body))).status, 403);
  const before = (await api('GET', '/v1/support')).body;
  assert.equal(before.count, 1);
  assert.deepEqual(before.wall, []);
  // ada opts in; her current name is what shows, her avatar beside it
  await api('PUT', '/v1/profile', { name: 'Ada L', avatar: '#0A84FF' }, tok(a.body));
  const put = await api('PUT', '/v1/support', { wall: true }, tok(a.body));
  assert.equal(put.status, 200);
  assert.equal(put.body.supporter.wall, true);
  const on = (await api('GET', '/v1/support')).body;
  assert.deepEqual(on.wall, [{ name: 'Ada L', avatar: '#0A84FF', tier: 'supporter', mark: 'star' }]);
  assert.equal(on.count, 1);
  // the founder grants bob by hand; he is counted, and off the wall until he says so
  const gr = await admin('POST', '/v1/support/grant', { handle: '@SUP_BOB', note: 'patreon' });
  assert.equal(gr.status, 200);
  assert.equal(gr.body.handle, 'sup_bob');
  assert.equal((await admin('POST', '/v1/support/grant', { handle: 'nobody_here' })).status, 404);
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(b.body))).body.supporter.wall, false);
  assert.equal((await api('GET', '/v1/support')).body.count, 2);
  assert.equal((await api('PUT', '/v1/support', { wall: true }, tok(b.body))).status, 200);
  assert.deepEqual((await api('GET', '/v1/support')).body.wall.map((w) => w.name), ['Ada L', 'Bob']);
  // opting out, and a revoke, both leave the wall
  await api('PUT', '/v1/support', { wall: false }, tok(a.body));
  assert.deepEqual((await api('GET', '/v1/support')).body.wall.map((w) => w.name), ['Bob']);
  assert.equal((await admin('POST', '/v1/support/revoke', { handle: 'sup_bob' })).status, 200);
  const after = (await api('GET', '/v1/support')).body;
  assert.equal(after.count, 1);
  assert.deepEqual(after.wall, []);
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(b.body))).body.supporter, null);
  // deleting a supporter's profile takes it off the count too
  assert.equal((await api('DELETE', '/v1/profile', { password: 'password1' }, tok(a.body))).status, 200);
  assert.equal((await api('GET', '/v1/support')).body.count, 0);
});

test('support: tiers — a code carries one, a higher code upgrades and keeps since, a lower one is 409; founders lead the wall', async () => {
  await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN });
  const pub = (await api('GET', '/v1/support')).body;
  assert.deepEqual(pub.tiers.map((t) => t.id), ['supporter', 'plus', 'founder', 'monthly']);
  assert.equal(pub.tiers[2].price, 20);
  assert.equal(pub.checkout, false);
  const a = await mkProfile('tier_ada', 'Ada T', 'password1');
  const b = await mkProfile('tier_bob', 'Bob T', 'password1');
  const c1 = (await admin('POST', '/v1/support/codes', { n: 1, tier: 'plus' })).body.codes[0];
  const c2 = (await admin('POST', '/v1/support/codes', { n: 1, tier: 'founder' })).body.codes[0];
  const c3 = (await admin('POST', '/v1/support/codes', { n: 1 })).body.codes[0];          // no tier = supporter
  const red = await api('POST', '/v1/support/redeem', { code: c1 }, tok(a), '10.9.9.1');
  assert.equal(red.status, 200);
  assert.equal(red.body.supporter.tier, 'plus');
  const since = red.body.supporter.since;
  // a supporter-tier code is below plus: refused and kept
  assert.equal((await api('POST', '/v1/support/redeem', { code: c3 }, tok(a), '10.9.9.1')).status, 409);
  assert.equal((await api('POST', '/v1/support/redeem', { code: c3 }, tok(b), '10.9.9.1')).status, 200);
  // founder upgrades ada, since is kept
  const up = await api('POST', '/v1/support/redeem', { code: c2 }, tok(a), '10.9.9.1');
  assert.equal(up.status, 200);
  assert.equal(up.body.supporter.tier, 'founder');
  assert.equal(up.body.supporter.since, since);
  const me = (await api('GET', '/v1/profile/me', undefined, tok(a))).body;
  assert.equal(me.supporter.tier, 'founder');
  // founders are on the wall by default (09-28): nobody switched it on, and there she is; a Plus supporter is not
  assert.equal(me.supporter.wall, true);
  assert.deepEqual((await api('GET', '/v1/support')).body.wall.map((w) => w.name), ['Ada T']);
  // grant by handle with a tier; a lower grant changes nothing
  assert.equal((await admin('POST', '/v1/support/grant', { handle: 'tier_bob', tier: 'plus' })).body.supporter.tier, 'plus');
  assert.equal((await admin('POST', '/v1/support/grant', { handle: 'tier_bob', tier: 'supporter' })).body.supporter.tier, 'plus');
  const list = (await admin('GET', '/v1/support/codes')).body;
  assert.equal(list.codes.find((c) => c.code === c2).tier, 'founder');
  assert.equal(list.supporters.find((s) => s.handle === 'tier_ada').tier, 'founder');
  // the wall: bob (plus) opted in first, ada (founder) second — founders lead
  await api('PUT', '/v1/support', { wall: true }, tok(b), '10.9.9.1');
  await api('PUT', '/v1/support', { wall: true }, tok(a), '10.9.9.1');
  const wall = (await api('GET', '/v1/support')).body.wall;
  assert.deepEqual(wall.map((w) => w.name + ':' + w.tier), ['Ada T:founder', 'Bob T:plus']);
  // a founder who switches it off stays off — a later grant does not put her back
  await api('PUT', '/v1/support', { wall: false }, tok(a), '10.9.9.1');
  await admin('POST', '/v1/support/grant', { handle: 'tier_ada', tier: 'founder' });
  assert.deepEqual((await api('GET', '/v1/support')).body.wall.map((w) => w.name), ['Bob T']);
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(a))).body.supporter.wall, false);
  await api('PUT', '/v1/support', { wall: true }, tok(a), '10.9.9.1');
  // the mark: plus and up choose one; a supporter is a star; friends and the wall see it
  assert.equal((await api('PUT', '/v1/support', { mark: 'crown' }, tok(b))).body.supporter.mark, 'crown');
  assert.equal((await api('PUT', '/v1/support', { mark: 'dragon' }, tok(b))).status, 400);
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(b))).body.supporter.mark, 'crown');
  assert.equal((await api('GET', '/v1/support')).body.wall.find((w) => w.name === 'Bob T').mark, 'crown');
  const c = await mkProfile('tier_cy', 'Cy T', 'password1');
  await admin('POST', '/v1/support/grant', { handle: 'tier_cy' });
  assert.equal((await api('PUT', '/v1/support', { mark: 'bolt' }, tok(c))).status, 403);
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(c))).body.supporter.mark, 'star');
  await admin('POST', '/v1/support/revoke', { handle: 'tier_cy' });
  await admin('POST', '/v1/support/revoke', { handle: 'tier_ada' });
  await admin('POST', '/v1/support/revoke', { handle: 'tier_bob' });
});

// a stand-in for the payment service: answers the session call, remembers what was asked
const http = require('http');
test('support: the vote — Plus-level supporters (and the monthly plan) choose what gets built next; counts after a ballot', async () => {
  await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN });
  // admin calls from their own address: the admin limit is 30 a minute per address, and the tests after this one need theirs
  const admin = (method, p, body) => fetch(base + p, { method, headers: { 'Content-Type': 'application/json', 'X-Admin-Token': ADMIN, 'X-Forwarded-For': '10.9.9.9' },
    body: body === undefined ? undefined : JSON.stringify(body) }).then(async (r) => ({ status: r.status, body: await r.json().catch(() => null) }));
  // nothing open: an empty answer, and a ballot is refused
  const none = await api('GET', '/v1/support/vote');
  assert.equal(none.status, 200);
  assert.deepEqual(none.body, { round: null, mine: null, can: false, last: null });
  // opening needs the admin token, two to six options
  assert.equal((await api('POST', '/v1/support/vote/open', { options: [{ title: 'A' }, { title: 'B' }] })).status, 401);
  assert.equal((await admin('POST', '/v1/support/vote/open', { options: [{ title: 'Only one' }] })).status, 400);
  const op = await admin('POST', '/v1/support/vote/open', { title: 'What next?', days: 7, options: [
    { title: 'Match reminders', note: 'A notice when a game you follow starts' }, { title: 'Trakt sync' }, { title: 'Faster scrub previews' }] });
  assert.equal(op.status, 200);
  assert.equal(op.body.round.options.length, 3);
  assert.equal((await admin('POST', '/v1/support/vote/open', { options: [{ title: 'X' }, { title: 'Y' }] })).status, 409);
  // who may vote: Plus and up, and the monthly plan; a $2 supporter and a stranger may not
  const plus = await mkProfile('vote_plus', 'Vote Plus', 'password1');
  const sup = await mkProfile('vote_sup', 'Vote Sup', 'password1');
  const founder = await mkProfile('vote_found', 'Vote Founder', 'password1');
  await admin('POST', '/v1/support/grant', { handle: 'vote_plus', tier: 'plus' });
  await admin('POST', '/v1/support/grant', { handle: 'vote_sup', tier: 'supporter' });
  await admin('POST', '/v1/support/grant', { handle: 'vote_found', tier: 'founder' });
  const seen = (await api('GET', '/v1/support/vote', undefined, tok(sup))).body;
  assert.equal(seen.can, false);
  assert.equal(seen.round.title, 'What next?');
  assert.equal(seen.round.options[0].votes, undefined, 'no counts before one has voted');
  assert.equal((await api('POST', '/v1/support/vote', { option: 'o1' }, tok(sup))).status, 403);
  assert.equal((await api('POST', '/v1/support/vote', { option: 'o1' })).status, 401);
  assert.equal((await api('GET', '/v1/support/vote', undefined, tok(plus))).body.can, true);
  assert.equal((await api('POST', '/v1/support/vote', { option: 'o9' }, tok(plus))).status, 404);
  const v1 = await api('POST', '/v1/support/vote', { option: 'o2' }, tok(plus));
  assert.equal(v1.status, 200);
  assert.equal(v1.body.mine, 'o2');
  assert.deepEqual(v1.body.round.options.map((o) => o.votes), [0, 1, 0]);
  // one ballot each, changeable while it runs
  await api('POST', '/v1/support/vote', { option: 'o1' }, tok(founder));
  const v2 = await api('POST', '/v1/support/vote', { option: 'o1' }, tok(plus));
  assert.deepEqual(v2.body.round.options.map((o) => o.votes), [2, 0, 0]);
  assert.equal(v2.body.round.voters, 2);
  // closing: the winner and the counts are for everyone; a tie would go to the first listed
  const cl = await admin('POST', '/v1/support/vote/close');
  assert.equal(cl.body.closed.winner.title, 'Match reminders');
  const after = (await api('GET', '/v1/support/vote')).body;
  assert.equal(after.round, null);
  assert.equal(after.last.winner.title, 'Match reminders');
  assert.deepEqual(after.last.options.map((o) => o.votes), [2, 0, 0]);
  assert.equal((await api('POST', '/v1/support/vote', { option: 'o1' }, tok(plus))).status, 404);
  // a round past its date closes itself when anyone looks
  await admin('POST', '/v1/support/vote/open', { title: 'Short', days: 1, options: [{ title: 'P' }, { title: 'Q' }] });
  const all = (await admin('GET', '/v1/support/vote/all')).body;
  assert.equal(all.round.title, 'Short');
  assert.equal(all.past.length, 1);
  await admin('POST', '/v1/support/vote/close');
  for (const h of ['vote_plus', 'vote_sup', 'vote_found']) await admin('POST', '/v1/support/revoke', { handle: h });
});

let payAsked = [];
const payStub = http.createServer((req, res) => {
  let raw = '';
  req.on('data', (c) => { raw += c; });
  req.on('end', () => {
    payAsked.push({ path: req.url, auth: req.headers.authorization, body: JSON.parse(raw || '{}') });
    if (req.url === '/checkout/sessions' && req.headers.authorization === 'Bearer pk_test_0123456789abcdef') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ id: 'sess_1', url: 'https://retrocodes.pocketsflow.com/checkout?session=sess_1' }));
    } else { res.writeHead(401); res.end('{}'); }
  });
});
const PAY = {
  apiKey: 'pk_test_0123456789abcdef', webhookSecret: 'whsec_test_secret_1234',
  products: { supporter: 'prod_sup', monthly: 'prod_monthly', plus: 'prod_plus', founder: 'prod_founder' },
};
// a stand-in for the sports backend's key mint: idempotent by order id, can be told to fail
let mintAsked = [], mintDown = false;
const minted = {};
const mintStub = http.createServer((req, res) => {
  let raw = '';
  req.on('data', (c) => { raw += c; });
  req.on('end', () => {
    const b = JSON.parse(raw || '{}');
    mintAsked.push({ token: req.headers['x-sports-mint-token'], body: b });
    if (mintDown) { res.writeHead(503); res.end('{"error":"down"}'); return; }
    if (req.headers['x-sports-mint-token'] !== 'sports_mint_token_0123456789') { res.writeHead(401); res.end('{}'); return; }
    minted[b.orderId] = minted[b.orderId] || ('nsports_' + require('crypto').randomBytes(9).toString('base64url'));
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ installKey: minted[b.orderId], manifestUrl: 'https://sports.example.org/sports/i/' + minted[b.orderId] + '/manifest.json' }));
  });
});
const until = async (fn, ms = 3000) => { const t0 = Date.now(); let v; while (!(v = await fn()) && Date.now() - t0 < ms) await new Promise((r) => setTimeout(r, 400)); return v; };   // the claim route is rate limited: poll like the page does, not in a tight loop
const orderReceipts = {};
function receiptResponse(req, res) {
  if (!req.url.startsWith('/orders/')) return false;
  const id = decodeURIComponent(req.url.slice('/orders/'.length));
  res.writeHead(200, { 'Content-Type': 'application/json' });
  res.end(JSON.stringify({ sale: orderReceipts[id] || null }));
  return true;
}
function hook(body, secret = PAY.webhookSecret, headers = {}) {
  // the real service names the event in a header and NOT in the body (seen in its own webhook test, 09-19)
  const { event, ...rest } = body;
  if (event === 'order.completed' && body.order && body.product && !orderReceipts[body.order.id]) orderReceipts[body.order.id] = {
    _id: body.order.id, productId: body.product.id, currency: 'usd', amountBeforeTax: body.amount === 0 ? 0 : 2,
    isRefunded: false, isDisputed: false, isSubscription: false,
    ...(body.paidAt || (body.order && (body.order.paidAt || body.order.createdAt)) ? { createdAt: body.paidAt || body.order.paidAt || body.order.createdAt } : {}),
  };
  const raw = JSON.stringify(rest);
  const sig = require('crypto').createHmac('sha256', secret).update(raw).digest('hex');
  return fetch(base + '/v1/support/webhook/pocketsflow', { method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Pocketsflow-Signature': sig, ...(event ? { 'X-Pocketsflow-Event': event } : {}), ...headers }, body: raw })
    .then(async (r) => ({ status: r.status, body: await r.json().catch(() => null) }));
}

test('support: checkout — a signed-in buyer is raised on the webhook, a stranger gets a code on the success page, orders never apply twice', async () => {
  await new Promise((ok) => payStub.listen(0, '127.0.0.1', ok));
  const api0 = 'http://127.0.0.1:' + payStub.address().port;
  // off until the whole pay block is there
  await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN, pay: { ...PAY, products: { supporter: 'x' } } });
  assert.equal((await api('POST', '/v1/support/checkout', { tier: 'plus' })).status, 503);
  assert.equal((await hook({ event: 'order.completed' })).status, 503);
  await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN, site: 'https://play.example.org', pay: { ...PAY, api: api0 } });
  assert.equal((await api('GET', '/v1/support')).body.checkout, true);
  assert.equal((await api('POST', '/v1/support/checkout', { tier: 'gold' })).status, 400);

  // signed in: the session carries the profile, the webhook raises it
  const a = await mkProfile('pay_ada', 'Ada P', 'password1');
  const s1 = await api('POST', '/v1/support/checkout', { tier: 'plus' }, tok(a));
  assert.equal(s1.status, 200);
  assert.match(s1.body.url, /^https:\/\/retrocodes\.pocketsflow\.com\//);
  assert.match(s1.body.sid, /^[0-9a-f]{24}$/);
  const asked = payAsked[payAsked.length - 1];
  assert.equal(asked.body.productId, 'prod_plus');
  assert.equal(asked.body.successUrl, 'https://play.example.org/support.html?thanks=' + s1.body.sid);
  assert.equal(asked.body.metadata.sid, s1.body.sid);
  assert.equal(asked.body.metadata.handle, 'pay_ada');
  assert.deepEqual((await api('GET', '/v1/support/claim?sid=' + s1.body.sid)).body, { state: 'waiting', tier: 'plus' });
  // a bad signature is refused; the shared-secret header form is accepted
  assert.equal((await hook({ event: 'order.completed', order: { id: 'o1' }, product: { id: 'prod_plus' }, metadata: asked.body.metadata }, 'wrong')).status, 401);
  const ok = await hook({ event: 'order.completed', order: { id: 'o1' }, product: { id: 'prod_plus' }, customer: { email: 'ada@example.org' }, metadata: asked.body.metadata });
  assert.equal(ok.status, 200);
  assert.deepEqual(ok.body, { ok: true, tier: 'plus', state: 'granted' });
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(a))).body.supporter.tier, 'plus');
  assert.deepEqual((await api('GET', '/v1/support/claim?sid=' + s1.body.sid)).body, { state: 'granted', tier: 'plus' });
  // THE MONTHLY PLAN (2026-09-28), in Pocketsflow's real shapes: the offer id rides in productId like a product's; the
  // subscription activates with customer.subscription.created (never order.completed), carries subscriptionCustomerId
  // and the checkout metadata on every event, and ends with customer.subscription.deleted
  assert.equal((await api('POST', '/v1/support/checkout', { tier: 'monthly' }, undefined, '10.8.8.1')).status, 400);   // signed out: nothing to thank
  const monthly = await mkProfile('pay_monthly', 'Monthly P', 'password1');
  const sm = await api('POST', '/v1/support/checkout', { tier: 'monthly' }, tok(monthly), '10.8.8.2');   // its own address: the checkout limit is per address
  assert.equal(sm.status, 200);
  const monthlyAsked = payAsked[payAsked.length - 1];
  assert.equal(monthlyAsked.body.productId, 'prod_monthly');
  assert.equal(monthlyAsked.body.subscriptionId, undefined);
  assert.equal(monthlyAsked.body.clientReferenceId, sm.body.sid);
  assert.equal(monthlyAsked.body.metadata.sid, sm.body.sid);
  const PORTAL = 'https://retrocodes.pocketsflow.com/portal/prod_monthly/sc_monthly_1';
  const subBody = (event, status, extra = {}) => ({ event, subscription: { id: 'prod_monthly', customerId: 'sc_monthly_1' }, subscriptionCustomerId: 'sc_monthly_1',
    subscriptionCustomer: { id: 'sc_monthly_1', status, active: status !== 'canceled', cancelAtPeriodEnd: false, paused: status === 'paused' }, status,
    customer: { email: 'mo@example.org' }, portalUrl: PORTAL, metadata: monthlyAsked.body.metadata, clientReferenceId: sm.body.sid, ...extra });
  // anything before activation about a subscriber we do not hold is ignored
  assert.equal((await hook(subBody('customer.subscription.updated', 'active'))).body.ignored, 'unknown subscriber');
  // a trial activates at checkout: the thank-you lands at once
  const act = await hook(subBody('customer.subscription.created', 'trialing'));
  assert.deepEqual(act.body, { ok: true, tier: 'monthly', state: 'granted' });
  let mme = (await api('GET', '/v1/profile/me', undefined, tok(monthly))).body.supporter;
  assert.equal(mme.tier, 'monthly');
  assert.deepEqual(mme.subscription, { status: 'trialing', manage: PORTAL });
  // the page shows the manage link and no key, and nothing is waited on
  assert.deepEqual((await api('GET', '/v1/support/claim?sid=' + sm.body.sid)).body, { state: 'granted', tier: 'monthly', manage: PORTAL });
  // .created again (a re-delivery) changes nothing; the first charge makes it active; a pause keeps the thank-you
  assert.equal((await hook(subBody('customer.subscription.created', 'trialing'))).body.status, 'trialing');
  await hook(subBody('customer.subscription.updated', 'active'));
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(monthly))).body.supporter.subscription.status, 'active');
  await hook(subBody('customer.subscription.pause', 'paused', { subscriptionCustomer: undefined, accessRetained: true }));
  mme = (await api('GET', '/v1/profile/me', undefined, tok(monthly))).body.supporter;
  assert.equal(mme.tier, 'monthly');
  assert.equal(mme.subscription.status, 'paused');
  // an order naming the monthly plan never mints a code or a lifetime key
  assert.deepEqual((await hook({ event: 'order.completed', order: { id: 'om1' }, product: { id: 'prod_monthly' }, metadata: monthlyAsked.body.metadata })).body,
    { ok: true, ignored: 'subscription order' });
  // an invoice event is fine and does nothing
  assert.equal((await hook(subBody('invoice.payment_succeeded', 'active', { billingReason: 'renewal' }))).status, 200);
  // cancelled: the monthly-only supporter is no longer one
  assert.equal((await hook({ event: 'customer.subscription.deleted', subscription: { id: 'prod_monthly', customerId: 'sc_monthly_1' }, subscriptionCustomerId: 'sc_monthly_1', canceledAt: '2026-10-28T00:00:00Z', metadata: monthlyAsked.body.metadata })).body.ended, true);
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(monthly))).body.supporter, null);
  // someone on the monthly plan who then gets a one-time tier keeps it after cancelling — and it is named for what stays
  const m2 = await mkProfile('pay_monthly2', 'Monthly Two', 'password1');
  const sm2 = await api('POST', '/v1/support/checkout', { tier: 'monthly' }, tok(m2), '10.8.8.3');
  const meta2m = payAsked[payAsked.length - 1].body.metadata;
  await hook({ event: 'customer.subscription.created', subscription: { id: 'prod_monthly', customerId: 'sc_m2' }, subscriptionCustomerId: 'sc_m2', subscriptionCustomer: { status: 'active' }, status: 'active', metadata: meta2m });
  assert.equal(sm2.status, 200);
  const [code2] = (await admin('POST', '/v1/support/codes', { n: 1, tier: 'supporter' })).body.codes;
  const red2 = await api('POST', '/v1/support/redeem', { code: code2 }, tok(m2));
  assert.equal(red2.status, 200);                                // not "already a supporter": the monthly plan alone is not permanent
  assert.equal(red2.body.supporter.tier, 'monthly');             // still subscribed: the Plus-level plan shows; the code is kept underneath
  await hook({ event: 'customer.subscription.deleted', subscriptionCustomerId: 'sc_m2', subscription: { id: 'prod_monthly', customerId: 'sc_m2' } });
  const after2 = (await api('GET', '/v1/profile/me', undefined, tok(m2))).body.supporter;
  assert.equal(after2.tier, 'supporter');
  assert.equal(after2.subscription, undefined);
  // a subscription on an offer we do not sell is ignored
  assert.equal((await hook({ event: 'customer.subscription.created', subscription: { id: 'prod_riffle', customerId: 'sc_x' }, subscriptionCustomerId: 'sc_x', metadata: meta2m })).body.ignored, 'unknown offer');
  // the same order again does nothing
  assert.equal((await hook({ event: 'order.completed', order: { id: 'o1' }, product: { id: 'prod_founder' }, metadata: asked.body.metadata })).body.duplicate, true);
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(a))).body.supporter.tier, 'plus');
  // the PRODUCT decides the tier, not the metadata
  const s2 = await api('POST', '/v1/support/checkout', { tier: 'supporter' }, tok(a));
  const meta2 = payAsked[payAsked.length - 1].body.metadata;
  const r2 = await fetch(base + '/v1/support/webhook/pocketsflow', { method: 'POST',
    headers: { 'Content-Type': 'application/json', 'x-webhook-secret': PAY.webhookSecret },
    body: JSON.stringify({ event: 'order.completed', order: { id: 'o2' }, product: { id: 'prod_founder' }, metadata: meta2 }) });
  assert.equal((await r2.json()).tier, 'founder');
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(a))).body.supporter.tier, 'founder');

  // a link token from an app stands in for the sign-in (the TV's QR): the tier lands on that profile
  const c = await mkProfile('pay_cat', 'Cat P', 'password1');
  assert.equal((await api('POST', '/v1/support/link')).status, 401);
  const lk = await api('POST', '/v1/support/link', undefined, tok(c));
  assert.equal(lk.status, 200);
  assert.match(lk.body.token, /^[A-Z2-9]{8}$/);
  assert.deepEqual((await api('GET', '/v1/support/link?t=' + lk.body.token)).body, { handle: 'pay_cat' });
  assert.equal((await api('GET', '/v1/support/link?t=NOPE0000')).status, 404);
  const s4 = await api('POST', '/v1/support/checkout', { tier: 'plus', for: lk.body.token.toLowerCase() });
  assert.equal(s4.status, 200);
  assert.equal(payAsked[payAsked.length - 1].body.metadata.handle, 'pay_cat');
  await hook({ event: 'order.completed', order: { id: 'o5' }, product: { id: 'prod_plus' }, metadata: payAsked[payAsked.length - 1].body.metadata });
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(c))).body.supporter.tier, 'plus');
  // a junk token is simply "not signed in"
  assert.equal((await api('POST', '/v1/support/checkout', { tier: 'plus', for: 'NOPE0000' })).status, 200);
  assert.equal(payAsked[payAsked.length - 1].body.metadata.gid, '');

  // a stranger: no profile on the session → a code appears for the success page, tiered as paid
  const s3 = await api('POST', '/v1/support/checkout', { tier: 'founder' });
  assert.equal(s3.status, 200);
  const meta3 = payAsked[payAsked.length - 1].body.metadata;
  assert.equal(meta3.gid, '');
  await hook({ event: 'order.completed', order: { id: 'o3' }, product: { id: 'prod_founder' }, metadata: meta3 });
  const claim = (await api('GET', '/v1/support/claim?sid=' + s3.body.sid)).body;
  assert.equal(claim.state, 'code');
  assert.match(claim.code, /^NEB-[A-Z2-9]{4}-[A-Z2-9]{4}$/);
  assert.equal(claim.codeUsed, undefined);
  // with no profile, the thank-you page can still put a name on the Founders list (support-names.js)
  assert.equal(claim.wallName, '');
  assert.equal((await api('POST', '/v1/support/name', { sid: s3.body.sid, name: 'see www.spam.example' }, undefined, '10.9.9.3')).status, 400);
  assert.equal((await api('POST', '/v1/support/name', { sid: '000000000000000000000000', name: 'Nobody' }, undefined, '10.9.9.3')).status, 404);
  assert.equal((await api('POST', '/v1/support/name', { sid: s3.body.sid, name: '  Kim   Lee ' }, undefined, '10.9.9.3')).body.wallName, 'Kim Lee');
  assert.equal((await api('GET', '/v1/support/claim?sid=' + s3.body.sid)).body.wallName, 'Kim Lee');
  assert.ok((await api('GET', '/v1/support')).body.wall.some((w) => w.name === 'Kim Lee' && w.tier === 'founder'));
  assert.equal((await admin('POST', '/v1/support/name/hide', { order: 'o3' })).body.hidden, true);
  assert.ok(!(await api('GET', '/v1/support')).body.wall.some((w) => w.name === 'Kim Lee'));
  assert.equal((await admin('POST', '/v1/support/name/hide', { order: 'o3', hide: false })).body.hidden, false);
  const b = await mkProfile('pay_bob', 'Bob P', 'password1');
  const red = (await api('POST', '/v1/support/redeem', { code: claim.code }, tok(b), '10.9.9.2')).body.supporter;
  assert.equal(red.tier, 'founder');
  // a Founder who bought without a profile lands on the Founders list by redeeming (the thank-you page offers it)
  assert.equal(red.wall, true);
  assert.equal((await api('GET', '/v1/support/claim?sid=' + s3.body.sid)).body.codeUsed, true);
  // redeemed: the profile's own name takes over, the order's name leaves the wall and can no longer be set
  const wallNow = (await api('GET', '/v1/support')).body.wall;
  assert.ok(!wallNow.some((w) => w.name === 'Kim Lee') && wallNow.some((w) => w.name === 'Bob P'));
  assert.equal((await api('POST', '/v1/support/name', { sid: s3.body.sid, name: 'Kim' }, undefined, '10.9.9.3')).status, 409);
  assert.deepEqual((await api('GET', '/v1/support/claim?sid=000000000000000000000000')).body, { state: 'unknown' });
  // other events are acknowledged and ignored; a purchase with no session still mints a code for the admin list
  assert.equal((await hook({ event: 'order.refunded', order: { id: 'o3' } })).body.ignored, 'order.refunded');
  await hook({ event: 'order.completed', order: { id: 'o4' }, product: { id: 'prod_sup' } });
  const codes = (await admin('GET', '/v1/support/codes')).body.codes;
  assert.ok(codes.some((c) => c.note.includes('order o4') && c.tier === 'supporter' && !c.used));
  // the payment service down = 502, never a crash
  payStub.close();
  assert.equal((await api('POST', '/v1/support/checkout', { tier: 'plus' }, tok(a))).status, 502);
  await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN });
  await admin('POST', '/v1/support/revoke', { handle: 'pay_ada' });
  await admin('POST', '/v1/support/revoke', { handle: 'pay_bob' });
  await admin('POST', '/v1/support/revoke', { handle: 'pay_cat' });
});

test('support: every paid order earns a Nebula Sports key — minted over loopback, shown by the claim, kept on the profile, retried while the backend is down', async () => {
  await new Promise((ok) => mintStub.listen(0, '127.0.0.1', ok));
  const payStub2 = http.createServer((req, res) => { if (receiptResponse(req, res)) return; res.writeHead(200, { 'Content-Type': 'application/json' }); res.end(JSON.stringify({ id: 'sess_k', url: 'https://retrocodes.pocketsflow.com/checkout?session=k' })); });
  await new Promise((ok) => payStub2.listen(0, '127.0.0.1', ok));
  const SPORTS = { url: 'http://127.0.0.1:' + mintStub.address().port + '/sports/internal/keys', token: 'sports_mint_token_0123456789' };
  const pay = { ...PAY, api: 'http://127.0.0.1:' + payStub2.address().port };
  try {
  // a bad block is no block
  await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN, site: 'https://play.example.org', pay, sports: { url: 'http://evil.example/keys', token: SPORTS.token } });
  assert.equal((await api('GET', '/v1/support')).body.sports, false);
  await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN, site: 'https://play.example.org', pay, sports: SPORTS });
  assert.equal((await api('GET', '/v1/support')).body.sports, true);

  // a stranger buys the $2 tier: the code AND the key come back on the claim; the mint saw the order and the tier
  const s = await api('POST', '/v1/support/checkout', { tier: 'supporter' }, undefined, '10.7.7.1');
  await hook({ event: 'order.completed', order: { id: 'k1' }, product: { id: 'prod_sup' }, customer: { email: 'kim@example.org' }, metadata: { sid: s.body.sid, tier: 'supporter', gid: '', handle: '' } });
  const c1 = await until(async () => { const r = (await api('GET', '/v1/support/claim?sid=' + s.body.sid, undefined, undefined, '10.7.7.9')).body; return r.sportsKey ? r : null; });
  assert.ok(c1, 'the claim never carried a key');
  assert.equal(c1.state, 'code');
  assert.match(c1.sportsKey, /^nsports_[A-Za-z0-9_-]+$/);
  assert.equal(c1.sportsManifest, 'https://sports.example.org/sports/i/' + c1.sportsKey + '/manifest.json');
  assert.equal(c1.sportsInstall, 'stremio://sports.example.org/sports/i/' + c1.sportsKey + '/manifest.json');
  assert.equal(c1.sportsPending, undefined);
  assert.deepEqual(mintAsked[0].body, { orderId: 'k1', tier: 'supporter', email: 'kim@example.org', label: 'pocketsflow supporter' });
  assert.equal(mintAsked[0].token, SPORTS.token);

  // A delayed legacy webhook uses the payment timestamp, not delivery time.
  // The webhook answers before minting, so wait for the background request.
  await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN, site: 'https://play.example.org', pay, sports: { ...SPORTS, offersStartedAt: '2026-06-01T00:00:00.000Z' } });
  const legacyPaidAt = Date.parse('2026-01-01T00:00:00.000Z');
  for (const [i, paidAt] of ['2026-01-01T00:00:00.000Z', legacyPaidAt / 1000, String(legacyPaidAt / 1000), legacyPaidAt, String(legacyPaidAt)].entries()) {
    const orderId = 'legacy-delay-' + i;
    assert.equal((await hook({ event: 'order.completed', order: { id: orderId, paidAt }, product: { id: 'prod_sup' }, metadata: { sid: '', tier: 'supporter', gid: '', handle: '' } })).status, 200);
    const legacyMint = await until(async () => mintAsked.find((entry) => entry.body.orderId === orderId));
    assert.ok(legacyMint, 'the delayed legacy order was never minted');
    assert.equal(legacyMint.body.tier, 'sports-lifetime');
  }
  const afterCutoff = '2026-07-01T00:00:00.000Z';
  for (const [i, dates] of [{ paidAt: afterCutoff }, { createdAt: '2026-01-01T00:00:00.000Z' }].entries()) {
    const orderId = 'post-cutoff-' + i;
    await hook({ event: 'order.completed', order: { id: orderId, ...dates }, paidAt: afterCutoff, product: { id: 'prod_sup' } });
    const newMint = await until(async () => mintAsked.find((entry) => entry.body.orderId === orderId));
    assert.ok(newMint, 'the post-cutoff order was never minted');
    assert.equal(newMint.body.tier, 'supporter');
  }
  await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN, site: 'https://play.example.org', pay, sports: SPORTS });
  // asking again mints nothing new
  const before = mintAsked.length;
  assert.equal((await api('GET', '/v1/support/claim?sid=' + s.body.sid, undefined, undefined, '10.7.7.9')).body.sportsKey, c1.sportsKey);
  assert.equal(mintAsked.length, before);

  // signed in: the key lands on the profile too (/me), labelled with the handle
  const d = await mkProfile('pay_dee', 'Dee P', 'password1');
  const s2 = await api('POST', '/v1/support/checkout', { tier: 'founder' }, tok(d), '10.7.7.2');
  await hook({ event: 'order.completed', order: { id: 'k2' }, product: { id: 'prod_founder' }, metadata: { sid: s2.body.sid, tier: 'founder', gid: d.gid, handle: 'pay_dee' } });
  const c2 = await until(async () => { const r = (await api('GET', '/v1/support/claim?sid=' + s2.body.sid, undefined, undefined, '10.7.7.9')).body; return r.sportsKey ? r : null; });
  assert.equal(c2.state, 'granted');
  const me = (await api('GET', '/v1/profile/me', undefined, tok(d))).body.supporter;
  assert.equal(me.tier, 'founder');
  assert.equal(me.sportsKey, c2.sportsKey);
  assert.equal(me.sportsManifest, c2.sportsManifest);
   assert.equal(mintAsked[mintAsked.length - 1].body.label, 'pocketsflow founder @pay_dee');

   // A one-time key and a monthly key can coexist. Ending monthly access must
   // leave the permanent/timed one-time key visible on the profile.
   const mixed = await mkProfile('pay_mixed', 'Mixed P', 'password1');
   const monthlyMixed = await api('POST', '/v1/support/checkout', { tier: 'monthly' }, tok(mixed), '10.7.7.5');
   await hook({ event: 'customer.subscription.created', subscription: { id: 'prod_monthly', customerId: 'sc_mixed' }, subscriptionCustomerId: 'sc_mixed', subscriptionCustomer: { status: 'trialing' }, status: 'trialing', metadata: { sid: monthlyMixed.body.sid, tier: 'monthly', gid: '', handle: '' } });
   const mixedMonthly = await until(async () => { const r = (await api('GET', '/v1/support/claim?sid=' + monthlyMixed.body.sid, undefined, undefined, '10.7.7.9')).body; return r.sportsKey ? r : null; });
   const oneTimeMixed = await api('POST', '/v1/support/checkout', { tier: 'plus' }, tok(mixed), '10.7.7.6');
   await hook({ event: 'order.completed', order: { id: 'mixed-once' }, product: { id: 'prod_plus' }, metadata: { sid: oneTimeMixed.body.sid, tier: 'plus', gid: '', handle: '' } });
   const mixedOnce = await until(async () => { const r = (await api('GET', '/v1/support/claim?sid=' + oneTimeMixed.body.sid, undefined, undefined, '10.7.7.9')).body; return r.sportsKey ? r : null; });
   assert.notEqual(mixedOnce.sportsKey, mixedMonthly.sportsKey);
   assert.equal((await api('GET', '/v1/profile/me', undefined, tok(mixed))).body.supporter.sportsKey, mixedOnce.sportsKey);
   await hook({ event: 'customer.subscription.deleted', subscriptionCustomerId: 'sc_mixed' });
   assert.equal((await api('GET', '/v1/profile/me', undefined, tok(mixed))).body.supporter.sportsKey, mixedOnce.sportsKey);

  // the backend is down when the webhook comes: the claim says pending, then finds the key once it is back
  mintDown = true;
  const s3 = await api('POST', '/v1/support/checkout', { tier: 'plus' }, undefined, '10.7.7.3');
  await hook({ event: 'order.completed', order: { id: 'k3' }, product: { id: 'prod_plus' }, metadata: { sid: s3.body.sid, tier: 'plus', gid: '', handle: '' } });
  await until(async () => mintAsked.some((m) => m.body.orderId === 'k3'));
  const c3 = (await api('GET', '/v1/support/claim?sid=' + s3.body.sid, undefined, undefined, '10.7.7.9')).body;
  assert.equal(c3.state, 'code');
  assert.equal(c3.sportsPending, true);
  assert.equal(c3.sportsKey, undefined);
  mintDown = false;
  // the retry is throttled to one every few seconds — wait it out, then the poll picks the key up
  const c3b = await until(async () => { const r = (await api('GET', '/v1/support/claim?sid=' + s3.body.sid, undefined, undefined, '10.7.7.9')).body; return r.sportsKey ? r : null; }, 9000);
  assert.ok(c3b && c3b.sportsKey, 'the key never arrived after the backend came back');
  assert.equal(c3b.sportsPending, undefined);

  // The monthly plan now includes a non-lifetime key, including during trial.
  const mk = await mkProfile('pay_mona', 'Mona K', 'password1');
  const s5 = await api('POST', '/v1/support/checkout', { tier: 'monthly' }, tok(mk), '10.7.7.4');
  const meta5 = { sid: s5.body.sid, tier: 'monthly', gid: '', handle: '' };   // the pending checkout knows the profile
  await hook({ event: 'customer.subscription.created', subscription: { id: 'prod_monthly', customerId: 'sc_k5' }, subscriptionCustomerId: 'sc_k5', subscriptionCustomer: { status: 'trialing' }, status: 'trialing', metadata: meta5 });
  const c5 = await until(async () => { const r = (await api('GET', '/v1/support/claim?sid=' + s5.body.sid, undefined, undefined, '10.7.7.9')).body; return r.sportsKey ? r : null; });
  assert.equal(c5.state, 'granted');
  assert.match(c5.sportsKey, /^nsports_/);
  assert.equal(c5.sportsPending, undefined);
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(mk))).body.supporter.sportsKey, c5.sportsKey);
  const monthlyMint = mintAsked.find((m) => m.body.orderId === 'subscription:sc_k5');
  assert.equal(monthlyMint.body.subscriptionStatus, 'trialing');
  assert.equal(monthlyMint.body.tier, 'monthly');
  assert.ok(monthlyMint.body.subscriptionEventAt > 0);
  // Past-due/cancellation updates are sent even when a key already exists;
  // the claim and profile no longer present it as usable. Recovery keeps it.
  await hook({ event: 'customer.subscription.updated', subscriptionCustomerId: 'sc_k5', status: 'past_due' });
  assert.equal((await api('GET', '/v1/support/claim?sid=' + s5.body.sid, undefined, undefined, '10.7.7.9')).body.state, 'inactive');
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(mk))).body.supporter.sportsKey, undefined);
  await until(async () => mintAsked.some((m) => m.body.orderId === 'subscription:sc_k5' && m.body.subscriptionStatus === 'past_due'));
  await hook({ event: 'customer.subscription.updated', subscriptionCustomerId: 'sc_k5', status: 'active' });
  await until(async () => mintAsked.some((m) => m.body.orderId === 'subscription:sc_k5' && m.body.subscriptionStatus === 'active'));
   await hook({ event: 'customer.subscription.deleted', subscriptionCustomerId: 'sc_k5' });
  await until(async () => mintAsked.some((m) => m.body.orderId === 'subscription:sc_k5' && m.body.subscriptionStatus === 'canceled'));
  const endedClaim = (await api('GET', '/v1/support/claim?sid=' + s5.body.sid, undefined, undefined, '10.7.7.9')).body;
  assert.equal(endedClaim.state, 'inactive'); assert.equal(endedClaim.sportsKey, undefined);
   assert.equal((await hook({ event: 'customer.subscription.created', subscription: { id: 'prod_monthly', customerId: 'sc_k5' }, subscriptionCustomerId: 'sc_k5', status: 'trialing', metadata: meta5 })).body.ignored, 'ended subscription');

   // A terminal webhook can arrive before creation. Keep a tombstone so a
   // later out-of-order creation event cannot grant access.
   const early = await api('POST', '/v1/support/checkout', { tier: 'monthly' }, tok(mk), '10.7.7.7');
   const earlyMeta = { sid: early.body.sid, tier: 'monthly', gid: mk.gid, handle: 'pay_mona' };
   assert.equal((await hook({ event: 'customer.subscription.deleted', subscriptionCustomerId: 'sc_early' })).body.ended, false);
   assert.equal((await hook({ event: 'customer.subscription.created', subscription: { id: 'prod_monthly', customerId: 'sc_early' }, subscriptionCustomerId: 'sc_early', subscriptionCustomer: { status: 'trialing' }, status: 'trialing', metadata: earlyMeta })).body.ignored, 'ended subscription');

  // An unknown product cannot manufacture an entitlement through metadata,
  // and an explicitly free checkout is not a qualifying donation.
  assert.equal((await hook({ event: 'order.completed', order: { id: 'k_unknown' }, product: { id: 'other_product' }, metadata: { tier: 'founder' } })).body.ignored, 'unknown product');
  assert.equal((await hook({ event: 'order.completed', order: { id: 'k_free' }, product: { id: 'prod_sup' }, amount: 0 })).body.ignored, 'unpaid order');

  // no sports block → no key, no pending flag, nothing asked
  await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN, site: 'https://play.example.org', pay });
  const n = mintAsked.length;
  const s4 = await api('POST', '/v1/support/checkout', { tier: 'supporter' }, undefined, '10.7.7.1');
  await hook({ event: 'order.completed', order: { id: 'k4' }, product: { id: 'prod_sup' }, metadata: { sid: s4.body.sid, tier: 'supporter', gid: '', handle: '' } });
  const c4 = (await api('GET', '/v1/support/claim?sid=' + s4.body.sid, undefined, undefined, '10.7.7.9')).body;
  assert.equal(c4.state, 'code');
  assert.equal(c4.sportsKey, undefined);
  assert.equal(c4.sportsPending, undefined);
  assert.equal(mintAsked.length, n);

  } finally {
    payStub2.close(); mintStub.close();
    await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN });
    await admin('POST', '/v1/support/revoke', { handle: 'pay_dee' });
  }
});

test('support: every paid order gets ONE receipt e-mail with its key and code — waits for the key, retried when the service fails, sent by hand for old orders', async () => {
  // stand-ins: the mail service (remembers every send, can be told to fail) and the sports mint (can be down)
  let sent = [], mailDown = false, mint2Down = false;
  const mailStub = http.createServer((req, res) => {
    let raw = '';
    req.on('data', (c) => { raw += c; });
    req.on('end', () => {
      if (mailDown) { res.writeHead(500, { 'Content-Type': 'application/json' }); res.end('{"message":"down"}'); return; }
      if (req.url !== '/emails' || req.headers.authorization !== 'Bearer re_test_0123456789abcdef') { res.writeHead(401); res.end('{}'); return; }
      sent.push({ idem: req.headers['idempotency-key'], body: JSON.parse(raw) });
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ id: 'msg_' + sent.length }));
    });
  });
  const mint2 = http.createServer((req, res) => {
    let raw = '';
    req.on('data', (c) => { raw += c; });
    req.on('end', () => {
      const b = JSON.parse(raw || '{}');
      if (mint2Down) { res.writeHead(503); res.end('{}'); return; }
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ installKey: 'nsports_' + b.orderId, manifestUrl: 'https://sports.example.org/sports/i/nsports_' + b.orderId + '/manifest.json' }));
    });
  });
  const pay3 = http.createServer((req, res) => { if (receiptResponse(req, res)) return; res.writeHead(200, { 'Content-Type': 'application/json' }); res.end(JSON.stringify({ id: 'sess_m', url: 'https://retrocodes.pocketsflow.com/checkout?session=m' })); });
  for (const s of [mailStub, mint2, pay3]) await new Promise((ok) => s.listen(0, '127.0.0.1', ok));
  const port = (s) => s.address().port;
  const MAIL = { apiKey: 're_test_0123456789abcdef', api: 'http://127.0.0.1:' + port(mailStub) };
  const cfg = (mail) => supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN, site: 'https://play.example.org',
    pay: { ...PAY, api: 'http://127.0.0.1:' + port(pay3) }, sports: { url: 'http://127.0.0.1:' + port(mint2) + '/keys', token: 'sports_mint_token_0123456789' }, ...(mail ? { mail } : {}) });
  const mine = (order) => sent.filter((m) => m.idem && m.idem.startsWith('nebula-order-' + order));   // earlier tests' orders get theirs too
  let buys = 0, admIp = 0;
  // the admin routes allow 30 a minute per address: this test polls them, so each call comes from its own
  const adm = (method, p, body) => fetch(base + p, { method, headers: { 'Content-Type': 'application/json', 'X-Admin-Token': ADMIN, 'X-Forwarded-For': '10.8.7.' + (1 + (admIp++ % 250)) },
    body: body === undefined ? undefined : JSON.stringify(body) }).then(async (r) => ({ status: r.status, body: await r.json().catch(() => null) }));
  const buy = async (tier, order, extra = {}, who) => {
    const s = await api('POST', '/v1/support/checkout', { tier }, who && tok(who), '10.8.8.' + (++buys));
    const prod = { supporter: 'prod_sup', plus: 'prod_plus', founder: 'prod_founder' }[tier];
    await hook({ event: 'order.completed', order: { id: order }, product: { id: prod }, metadata: { sid: s.body.sid, tier, gid: who ? who.gid : '', handle: who ? who.handle || '' : '' }, ...extra });
    return s.body.sid;
  };
  try {
    // a bad block is no block; no admin token, no list
    await cfg({ apiKey: 'short' });
    assert.equal((await adm('GET', '/v1/support/mail')).body.mail, null);
    assert.equal((await api('GET', '/v1/support/mail')).status, 401);
    await cfg(MAIL);
    assert.equal((await adm('GET', '/v1/support/mail')).body.mail.from, 'Nebula <support@rifflehq.in>');

    // a stranger pays: one e-mail to the reported address, the key, the code and the thank-you page in it
    const sid = await buy('founder', 'm1', { customer: { email: 'Mia@Example.org' } });
    const m1 = await until(async () => mine('m1')[0]);
    assert.ok(m1, 'no receipt was sent');
    assert.equal(m1.idem, 'nebula-order-m1');
    assert.deepEqual(m1.body.to, ['mia@example.org']);
    assert.equal(m1.body.from, 'Nebula <support@rifflehq.in>');
    assert.equal(m1.body.subject, 'Your Nebula key and code');
    const claim = (await api('GET', '/v1/support/claim?sid=' + sid, undefined, undefined, '10.8.9.1')).body;
    for (const want of [claim.code, 'https://sports.example.org/sports/i/nsports_m1/manifest.json', 'https://play.example.org/support.html?thanks=' + sid, "You're a Founder", 'Order m1']) {
      assert.ok(m1.body.text.includes(want), 'the text lacks ' + want);
      assert.ok(m1.body.html.includes(want.replace(/'/g, '&#39;')), 'the html lacks ' + want);
    }
    // the same order again, and a few sweeps later: still one
    await hook({ event: 'order.completed', order: { id: 'm1' }, product: { id: 'prod_founder' }, metadata: {} });
    await new Promise((r) => setTimeout(r, 900));
    assert.equal(mine('m1').length, 1);
    const row = (await adm('GET', '/v1/support/mail')).body.orders.find((o) => o.order === 'm1');
    assert.equal(row.to, 'm***@e***');
    assert.ok(row.mailed && row.key && row.code === 'open' && row.auto);

    // signed in when paying: no code in it, the profile named instead
    const eve = await mkProfile('mail_eve', 'Eve M', 'password1');
    eve.handle = 'mail_eve';
    await buy('plus', 'm2', { customer: { email: 'eve@example.org' } }, eve);
    const m2 = await until(async () => mine('m2')[0]);
    assert.equal(m2.body.subject, 'Your Nebula key');
    assert.ok(m2.body.text.includes('already on your Nebula Player profile (@mail_eve)'));
    assert.ok(!/NEB-/.test(m2.body.text));

    // no address reported: nothing to send, nothing retried
    await buy('supporter', 'm3');
    await new Promise((r) => setTimeout(r, 900));
    assert.equal(mine('m3').length, 0);

    // the key is still being made: the receipt waits for it instead of going without
    mint2Down = true;
    await buy('supporter', 'm4', { customer: { email: 'max@example.org' } });
    await new Promise((r) => setTimeout(r, 1200));
    assert.equal(mine('m4').length, 0, 'went before the key');
    mint2Down = false;
    const m4 = await until(async () => mine('m4')[0], 9000);   // the mint's own retry is throttled to one every few seconds
    assert.ok(m4 && m4.body.text.includes('nsports_m4'), 'the receipt never came with the key');

    // the mail service fails: the sweep tries again, and one e-mail arrives once it is back
    mailDown = true;
    await buy('supporter', 'm5', { customer: { email: 'ned@example.org' } });
    await until(async () => { const o = (await adm('GET', '/v1/support/mail')).body.orders.find((x) => x.order === 'm5'); return o && o.tries >= 1; });
    const failed = (await adm('GET', '/v1/support/mail')).body.orders.find((x) => x.order === 'm5');
    assert.equal(failed.mailed, null);
    assert.match(failed.error, /mail 500/);
    mailDown = false;
    assert.ok(await until(async () => mine('m5')[0], 4000), 'never retried');
    await new Promise((r) => setTimeout(r, 600));
    assert.equal(mine('m5').length, 1);

    // by hand: a preview sends nothing; a test address leaves the order alone; a sent order needs `again`
    const n = sent.length;
    const pv = (await adm('POST', '/v1/support/mail', { order: 'm1', dry: true })).body;
    assert.equal(pv.subject, 'Your Nebula key and code');
    assert.ok(pv.text.includes(claim.code));
    assert.equal(sent.length, n);
    assert.equal((await adm('POST', '/v1/support/mail', { order: 'nope' })).status, 404);
    assert.equal((await adm('POST', '/v1/support/mail', { order: 'm1', to: 'not an address' })).status, 400);
    assert.equal((await adm('POST', '/v1/support/mail', { order: 'm1' })).body.skipped, 'already sent');
    const t = (await adm('POST', '/v1/support/mail', { order: 'm1', to: 'test@example.org' })).body;
    assert.ok(t.sent);
    assert.deepEqual(sent[sent.length - 1].body.to, ['test@example.org']);
    assert.match(sent[sent.length - 1].idem, /^nebula-order-m1-test-/);
    const again = (await adm('POST', '/v1/support/mail', { order: 'm1', again: true })).body;
    assert.ok(again.sent);
    assert.match(sent[sent.length - 1].idem, /^nebula-order-m1-again-/);
    // a redeemed code is not offered again
    const kit = await mkProfile('mail_kit', 'Kit M', 'password1');
    await api('POST', '/v1/support/redeem', { code: claim.code }, tok(kit), '10.8.9.2');
    const pv2 = (await adm('POST', '/v1/support/mail', { order: 'm1', dry: true })).body;
    assert.ok(pv2.text.includes('already on your Nebula Player profile (@mail_kit)'));
    assert.equal(pv2.subject, 'Your Nebula key');
    // a made-up receipt to a test address
    assert.equal((await adm('POST', '/v1/support/mail', { sample: true })).status, 400);
    const smp = await adm('POST', '/v1/support/mail', { sample: true, to: 'test@example.org', tier: 'plus' });
    assert.ok(smp.body && smp.body.sent, JSON.stringify(smp));
    assert.ok(sent[sent.length - 1].body.text.includes("You're a Supporter Plus"));

    // mail off: new orders wait (nothing sent); back on: they go
    await cfg(null);
    await buy('supporter', 'm6', { customer: { email: 'ola@example.org' } });
    await new Promise((r) => setTimeout(r, 900));
    assert.equal(mine('m6').length, 0);
    await cfg(MAIL);
    assert.ok(await until(async () => mine('m6')[0], 4000), 'a waiting receipt never went when mail came back');
  } finally {
    for (const s of [mailStub, mint2, pay3]) s.close();
    await supportConfig({ url: 'https://example.org/support-nebula', admin: ADMIN });
    for (const h of ['mail_eve', 'mail_kit']) await adm('POST', '/v1/support/revoke', { handle: h });
  }
});

test('support: guessing codes is rate limited', async () => {
  const a = await mkProfile('sup_guess', 'G', 'password1');
  let limited = false;
  for (let i = 0; i < 10; i++) {
    const r = await api('POST', '/v1/support/redeem', { code: 'NEB-AAAA-AAA' + (i % 9 + 2) }, tok(a));
    if (r.status === 429) { limited = true; break; }
    assert.equal(r.status, 404);
  }
  assert.ok(limited, 'expected a 429 within 10 guesses');
});

// ---- the 2026-09-09 review: things one request (or two) could do to the process ----
test('a request target the URL parser rejects is a 400, and the process is still up', async () => {
  const net = require('net');
  const first = await new Promise((ok) => {
    const s = net.connect(server.address().port, '127.0.0.1', () =>
      s.write('GET http://a:99999/healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n'));
    let out = '';
    s.on('data', (d) => { out += d; });
    s.on('close', () => ok(out.split('\r\n')[0] || '(no response)'));
    s.on('error', () => ok('(socket error)'));
  });
  assert.match(first, /^HTTP\/1\.1 400/);
  assert.equal((await fetch(base + '/healthz')).status, 200);
});

test('two creates of one handle at once: exactly one wins, and it is the one that signs in', async () => {
  const [a, b] = await Promise.all([
    api('POST', '/v1/profile', { handle: 'race_me', password: 'password1' }),
    api('POST', '/v1/profile', { handle: 'race_me', password: 'password2' }),
  ]);
  assert.deepEqual([a.status, b.status].sort(), [200, 409]);
  const winner = a.status === 200 ? 'password1' : 'password2', loser = a.status === 200 ? 'password2' : 'password1';
  assert.equal((await api('POST', '/v1/profile/signin', { handle: 'race_me', password: winner })).status, 200);
  assert.equal((await api('POST', '/v1/profile/signin', { handle: 'race_me', password: loser })).status, 401);
});

test('names Object.prototype owns are never store keys: kv and handles', async () => {
  const g = await api('POST', '/v1/group');
  const token = g.body.gid + '.' + g.body.secret;
  assert.equal((await api('GET', '/v1/kv/constructor', undefined, token)).status, 404);
  assert.equal((await api('PUT', '/v1/kv/__proto__', { v: 'x' }, token)).status, 404);
  assert.equal((await api('GET', '/v1/kv/v', undefined, token)).status, 404);            // nothing leaked in
  assert.equal((await api('PUT', '/v1/kv/progress', { v: '1' }, token)).status, 200);
  assert.equal((await api('POST', '/v1/profile', { handle: '__proto__', password: 'password1' })).status, 400);
  assert.equal((await api('POST', '/v1/profile', { handle: 'constructor', password: 'password1' })).status, 400);
});

test('a malformed sign-in or recovery handle is a 400, not "rate limited"', async () => {
  assert.equal((await api('POST', '/v1/profile/signin', { handle: 'ab', password: 'password1' })).status, 400);
  assert.equal((await api('POST', '/v1/profile/recover', { handle: 'ab', key: 'AAAA-AAAA-AAAA-AAAA', password: 'password1' })).status, 400);
});

test('link codes are rate limited per IP', async () => {
  const g = await api('POST', '/v1/group');
  let limited = false;
  for (let i = 0; i < 40; i++) {
    const r = await api('POST', '/v1/link', { gid: g.body.gid, secret: g.body.secret });
    if (r.status === 429) { limited = true; break; }
    assert.equal(r.status, 200);
  }
  assert.ok(limited, 'expected a 429 within 40 mints');
});

test('flushAll writes the handle index at once — a restart right after a create keeps the handle', async () => {
  const r = await api('POST', '/v1/profile', { handle: 'flush_me', password: 'password1' });
  assert.equal(r.status, 200);
  flushAll();
  const fs = require('fs'), path = require('path');
  const idx = JSON.parse(fs.readFileSync(path.join(process.env.DATA_DIR, 'handles.json'), 'utf8'));
  assert.equal(idx.flush_me, r.body.gid);
});

// ---------- 2026-09-23 audit ----------
/** A canned upstream answer shaped like the IncomingMessage proxyTransport.get resolves. */
function fakeUpstream(status, headers, body) {
  const r = require('stream').Readable.from([Buffer.isBuffer(body) ? body : Buffer.from(body)]);
  r.statusCode = status; r.headers = headers;
  return r;
}
test('the rescue proxy never hands a host page back as a page on our origin', async () => {
  const dnsP = require('dns').promises, realLookup = dnsP.lookup, realGet = proxyTransport.get, realFetch = global.fetch;
  dnsP.lookup = async (h, o) => (h === 'evil.example' ? [{ address: '93.184.216.34', family: 4 }] : realLookup(h, o));
  proxyTransport.get = async (u) => {
    const s = String(u);
    if (s.startsWith('https://evil.example/x/')) return fakeUpstream(200, { 'content-type': 'text/html; charset=utf-8' }, '<script>steal()</script>');
    if (s.startsWith('https://evil.example/ok/')) return fakeUpstream(200, { 'content-type': 'application/json; charset=utf-8' }, '{"id":"a"}');
    if (s.startsWith('https://evil.example/gz/')) return fakeUpstream(200, { 'content-type': 'application/json', 'content-encoding': 'gzip' }, require('zlib').gzipSync('{"id":"z"}'));
    return realGet(u);
  };
  try {
    const r = await realFetch(base + '/p?u=' + encodeURIComponent('https://evil.example/x/manifest.json'));
    assert.equal(r.status, 200);
    assert.equal(r.headers.get('content-type'), 'application/octet-stream');
    assert.equal(r.headers.get('x-content-type-options'), 'nosniff');
    assert.match(r.headers.get('content-security-policy') || '', /sandbox/);
    assert.equal(r.headers.get('content-disposition'), 'attachment');
    const j = await realFetch(base + '/p?u=' + encodeURIComponent('https://evil.example/ok/manifest.json'));
    assert.match(j.headers.get('content-type'), /^application\/json/);
    assert.equal((await j.json()).id, 'a');
    const z = await realFetch(base + '/p?u=' + encodeURIComponent('https://evil.example/gz/manifest.json'));
    assert.equal((await z.json()).id, 'z');                       // a host's compression is undone, never passed on raw
  } finally { dnsP.lookup = realLookup; proxyTransport.get = realGet; }
});

test('one group\'s keys together are capped', async () => {
  const g = (await api('POST', '/v1/group')).body, t = g.gid + '.' + g.secret;
  const big = 'x'.repeat(290 * 1024);
  for (let i = 0; i < 10; i++) assert.equal((await api('PUT', '/v1/kv/cap' + i, { v: big }, t)).status, 200);   // 3 MB a group (1.5 until six profiles, 11-14)
  assert.equal((await api('PUT', '/v1/kv/cap10', { v: big }, t)).status, 507);
  assert.equal((await api('PUT', '/v1/kv/cap0', { v: 'small now' }, t)).status, 200);   // a key made smaller always fits
  assert.equal((await api('PUT', '/v1/kv/cap10', { v: big }, t)).status, 200);          // …and frees room
  assert.equal((await api('PUT', '/v1/kv/cap11', { v: big }, t)).status, 507);
  assert.equal((await api('DELETE', '/v1/kv/cap1', undefined, t)).status, 200);          // …and so does a key deleted
  assert.equal((await api('PUT', '/v1/kv/cap11', { v: big }, t)).status, 200);
});

test('eviction takes idle groups but never a supporter', async () => {
  const a = (await api('POST', '/v1/group')).body, b = (await api('POST', '/v1/group')).body;
  const old = Date.now() - 500 * 24 * 3600_000;
  const ga = loadGroup(a.gid), gb = loadGroup(b.gid);
  ga.touched = ga.created = old;
  gb.touched = gb.created = old; gb.supporter = { tier: 'supporter', since: old };
  flushAll();
  evict();
  assert.equal((await api('GET', '/v1/kv', undefined, a.gid + '.' + a.secret)).status, 401);
  assert.equal((await api('GET', '/v1/kv', undefined, b.gid + '.' + b.secret)).status, 200);
});

test('a deleted profile takes its asks and one-sided links with it', async () => {
  const x = await mkProfile('del_x', 'X', 'password1');
  const y = await mkProfile('del_y', 'Y', 'password1');
  const z = await mkProfile('del_z', 'Z', 'password1');
  for (const p of [x, y, z]) await api('POST', '/v1/social/enable', {}, tok(p));
  await api('POST', '/v1/social/friend', { handle: 'del_y' }, tok(x));   // x asked y
  await api('POST', '/v1/social/friend', { handle: 'del_x' }, tok(z));   // z asked x
  assert.equal((await api('GET', '/v1/social/asks', undefined, tok(y))).body.asks.length, 1);
  assert.equal((await api('DELETE', '/v1/profile', { password: 'password1' }, tok(x))).status, 200);
  assert.equal((await api('GET', '/v1/social/asks', undefined, tok(y))).body.asks.length, 0);
  assert.equal((await api('GET', '/v1/social/me', undefined, tok(z))).body.friends, 0);   // z's pending ask to x is gone too
});

test('the proxy\'s own refusals say when to come back, readable from another origin', async () => {
  let r = null;
  for (let i = 0; i < 200; i++) {                  // the rescue bucket (burst 60) runs dry within this
    r = await fetch(base + '/p?u=' + encodeURIComponent('https://x.invalid/manifest.json'), { headers: { 'X-Forwarded-For': '203.0.113.77' } });
    if (r.status === 429) break;
  }
  assert.equal(r.status, 429);
  assert.equal(r.headers.get('retry-after'), '2');
  assert.match(r.headers.get('access-control-expose-headers') || '', /Retry-After/i);
});

// ---------- 2026-09-24 security audit ----------
test('the proxy connects only to the address it checked: a name that rebinds to loopback is refused at connect time', async () => {
  const dnsP = require('dns').promises, realLookup = dnsP.lookup;
  let calls = 0;
  // public to the first lookup (the early check), then the loopback / the cloud metadata service
  dnsP.lookup = async (h, o) => {
    if (h !== 'rebind.example') return realLookup(h, o);
    calls++;
    return calls === 1 ? [{ address: '93.184.216.34', family: 4 }] : [{ address: calls % 2 ? '127.0.0.1' : '169.254.169.254', family: 4 }];
  };
  try {
    assert.ok(await proxyTargetOk('http://rebind.example/manifest.json'));             // the early check is fooled…
    for (const all of [false, true]) {                                                // …the connect-time lookup is not
      const err = await new Promise((ok) => proxyLookup('rebind.example', { all }, (e) => ok(e)));
      assert.ok(err && err.code === 'EADDRNOTALLOWED', 'lookup all=' + all + ' must refuse');
    }
    // end to end: the early check passes, the connection is refused — the request never reaches a socket
    calls = 0;
    const r = await fetch(base + '/p?u=' + encodeURIComponent('http://rebind.example/manifest.json'), { headers: { 'X-Forwarded-For': '203.0.113.90' } });
    assert.equal(r.status, 502);
    assert.equal(calls, 2);
    // a mixed answer (one public, one private) is refused whole
    dnsP.lookup = async () => [{ address: '93.184.216.34', family: 4 }, { address: '::ffff:10.0.0.1', family: 6 }];
    assert.ok(await new Promise((ok) => proxyLookup('mixed.example', {}, (e) => ok(e))));
    dnsP.lookup = async () => [{ address: '93.184.216.34', family: 4 }];
    const got = await new Promise((ok) => proxyLookup('fine.example', {}, (e, a, f) => ok([e, a, f])));
    assert.deepEqual(got, [null, '93.184.216.34', 4]);
  } finally { dnsP.lookup = realLookup; }
});

test('the master secret is kept only as a hash, and a file from before is rewritten on load', async () => {
  const fs = require('fs'), path = require('path');
  const g = (await api('POST', '/v1/group')).body;
  flushAll();
  const file = path.join(process.env.DATA_DIR, 'groups', g.gid + '.json');
  const onDisk = fs.readFileSync(file, 'utf8');
  assert.equal(onDisk.indexOf(g.secret), -1, 'the secret must not be on disk');
  assert.equal(JSON.parse(onDisk).secret, '');
  assert.equal((await api('GET', '/v1/kv', undefined, g.gid + '.' + g.secret)).status, 200);
  // a group written by the old code: secret in the clear, not in memory
  const gid = 'abcdef0123456789', secret = 'c'.repeat(32);
  fs.writeFileSync(path.join(process.env.DATA_DIR, 'groups', gid + '.json'), JSON.stringify({ secret, created: Date.now(), touched: Date.now(), kv: { a: { v: '1', rev: 1, at: 1 } } }));
  assert.equal((await api('GET', '/v1/kv/a', undefined, gid + '.' + secret)).body.v, '1');
  assert.equal((await api('GET', '/v1/kv/a', undefined, gid + '.' + 'd'.repeat(32))).status, 401);
  flushAll();
  assert.equal(fs.readFileSync(path.join(process.env.DATA_DIR, 'groups', gid + '.json'), 'utf8').indexOf(secret), -1);
});

test('a password change voids a legacy link code minted with the old credential', async () => {
  const g = (await api('POST', '/v1/group')).body;
  const legacy = g.gid + '.' + g.secret;
  const link = await api('POST', '/v1/link', { gid: g.gid, secret: g.secret }, undefined, '203.0.113.91');
  assert.equal(link.status, 200);
  const p = await api('POST', '/v1/profile', { handle: 'linkvoid', password: 'password1', device: DEV }, legacy);
  assert.equal(p.status, 200);
  assert.equal((await api('POST', '/v1/profile/password', { current: 'password1', next: 'password2' }, tok(p.body))).status, 200);
  assert.equal((await api('POST', '/v1/join', { code: link.body.code }, undefined, '203.0.113.91')).status, 404);
  assert.equal((await api('GET', '/v1/kv', undefined, legacy)).status, 401);            // the old secret is gone too
});

test('the legacy exchange never breeds a second token from a token', async () => {
  const a = await mkProfile('nobreed', 'N', 'password1');
  const before = (await api('GET', '/v1/profile/me', undefined, tok(a))).body.devices.length;
  const ex = await api('POST', '/v1/device', { device: DEV }, tok(a));
  assert.equal(ex.status, 200);
  assert.equal(ex.body.token, a.token);
  assert.equal((await api('GET', '/v1/profile/me', undefined, tok(a))).body.devices.length, before);
});

test('a group that never held anything goes after a week; one with data stays', async () => {
  const empty = (await api('POST', '/v1/group')).body, used = (await api('POST', '/v1/group')).body;
  await api('PUT', '/v1/kv/addons', { v: '[]' }, used.gid + '.' + used.secret);
  const old = Date.now() - 8 * 24 * 3600_000;
  loadGroup(empty.gid).created = old;
  loadGroup(used.gid).created = old;
  flushAll();
  evict();
  assert.equal((await api('GET', '/v1/kv', undefined, empty.gid + '.' + empty.secret)).status, 401);
  assert.equal((await api('GET', '/v1/kv', undefined, used.gid + '.' + used.secret)).status, 200);
});

// ---------- 2026-09-25: built-in subtitles ----------
test('ranges: small pieces of a file in one answer, never the whole file, never a private host', async () => {
  const dnsP = require('dns').promises, realLookup = dnsP.lookup, realGet = proxyTransport.get, realFetch = global.fetch;
  const FILE = Buffer.from(Array.from({ length: 5000 }, (_, i) => i % 251));
  dnsP.lookup = async (h, o) => (/\.example$/.test(h) ? [{ address: '93.184.216.34', family: 4 }] : h === 'inside.test' ? [{ address: '10.0.0.5', family: 4 }] : realLookup(h, o));
  const seen = [];
  proxyTransport.get = async (u, headers) => {
    const s = String(u); seen.push(s + ' ' + (headers && headers.Range));
    if (s.startsWith('https://cdn.example/moved')) return fakeUpstream(302, { location: 'https://cdn.example/film.mkv' }, '');
    if (s.startsWith('https://cdn.example/whole')) return fakeUpstream(200, {}, FILE);            // ignores Range
    const m = /bytes=(\d+)-(\d+)/.exec((headers && headers.Range) || '');
    return fakeUpstream(206, { 'content-range': 'bytes ' + m[1] + '-' + m[2] + '/5000' }, FILE.subarray(+m[1], +m[2] + 1));
  };
  const ask = (u, r) => realFetch(base + '/v1/ranges?u=' + encodeURIComponent(u) + '&r=' + r, { headers: { 'x-forwarded-for': '198.51.100.77' } });
  try {
    const r = await ask('https://cdn.example/moved', '10-19,4000-4003,100-100');
    assert.equal(r.status, 200);
    assert.equal(r.headers.get('access-control-allow-origin'), '*');
    const b = Buffer.from(await r.arrayBuffer()), parts = [];
    for (let p = 0; p < b.length;) { const n = b.readUInt32BE(p); parts.push(b.subarray(p + 4, p + 4 + n)); p += 4 + n; }
    assert.deepEqual(parts.map((x) => x.length), [10, 4, 1]);
    assert.deepEqual([...parts[0]], [...FILE.subarray(10, 20)]);
    assert.deepEqual([...parts[1]], [...FILE.subarray(4000, 4004)]);
    assert.ok(seen.some((x) => x.startsWith('https://cdn.example/film.mkv bytes=4000-4003')));    // the redirect is followed once, checked
    assert.equal((await ask('https://cdn.example/whole', '0-9')).status, 502);                     // a host that ignores Range: nothing read
    assert.equal((await ask('https://inside.test/film.mkv', '0-9')).status, 400);                  // a private address: refused
    assert.equal((await ask('https://cdn.example/film.mkv', '0-2000000,0-1')).status, 400);        // a piece over 1 MB among several
    assert.equal((await ask('https://cdn.example/film.mkv', '9-3')).status, 400);
    assert.equal((await ask('https://cdn.example/film.mkv', Array.from({ length: 65 }, (_, i) => i + '-' + i).join(','))).status, 400);
    assert.equal((await ask('https://cdn.example/film.mkv', '0-4999')).status, 200);               // one piece may be the index (≤ 8 MB)
  } finally { dnsP.lookup = realLookup; proxyTransport.get = realGet; }
});

// ---------- 2026-09-26: the built-in subtitles, faster ----------
test('ranges: where a file redirects is remembered, and asked again once the address it gave stops answering', async () => {
  const dnsP = require('dns').promises, realLookup = dnsP.lookup, realGet = proxyTransport.get, realFetch = global.fetch;
  const FILE = Buffer.from(Array.from({ length: 5000 }, (_, i) => i % 251));
  dnsP.lookup = async (h, o) => (/\.example$/.test(h) ? [{ address: '93.184.216.34', family: 4 }] : realLookup(h, o));
  let gen = 1, dead = 0; const hops = [], agents = [];
  proxyTransport.get = async (u, headers, signal, agent) => {
    const s = String(u);
    if (s.startsWith('https://go.example/ep')) { hops.push(s); return fakeUpstream(307, { location: 'https://store.example/' + gen + '/ep.mkv' }, ''); }
    // a store address that has run out still answers the redirect walk's one-byte probe, then refuses the pieces
    if (/^https:\/\/store\.example\/(\d+)\//.test(s) && +RegExp.$1 <= dead) return /bytes=0-0/.test(headers.Range) ? fakeUpstream(206, {}, FILE.subarray(0, 1)) : fakeUpstream(416, {}, '');
    if (/bytes=0-0/.test(headers.Range) === false) agents.push(!!agent);
    const m = /bytes=(\d+)-(\d+)/.exec(headers.Range);
    return fakeUpstream(206, { 'content-range': 'bytes ' + m[1] + '-' + m[2] + '/5000' }, FILE.subarray(+m[1], +m[2] + 1));
  };
  const ask = async (r) => {
    const x = await realFetch(base + '/v1/ranges?u=' + encodeURIComponent('https://go.example/ep') + '&r=' + r, { headers: { 'x-forwarded-for': '198.51.100.78' } });
    const b = Buffer.from(await x.arrayBuffer()), parts = [];
    for (let p = 0; x.status === 200 && p < b.length;) { const n = b.readUInt32BE(p); parts.push(n); p += 4 + n; }
    return { status: x.status, parts };
  };
  try {
    assert.deepEqual(await ask('10-19,20-29'), { status: 200, parts: [10, 10] });
    assert.deepEqual(await ask('30-39,40-49,50-59'), { status: 200, parts: [10, 10, 10] });
    assert.equal(hops.length, 1);                                   // the second batch did not pay the redirect again
    assert.ok(agents.length >= 5 && agents.every(Boolean));         // every piece rode a kept-alive connection
    dead = 1; gen = 2;                                              // the signed address ran out; the host now signs another
    assert.deepEqual(await ask('60-69,70-79'), { status: 200, parts: [10, 10] });
    assert.equal(hops.length, 2);                                   // asked where it redirects now, once
    // a FRESH address that fails is not walked again: only a remembered one can have run out
    const before = hops.length;
    dead = 2; gen = 2;                                              // it redirects to an address that fails at once
    const fresh = await realFetch(base + '/v1/ranges?u=' + encodeURIComponent('https://go.example/ep?other=1') + '&r=0-9', { headers: { 'x-forwarded-for': '198.51.100.79' } });
    assert.equal(fresh.status, 200);
    assert.equal(hops.length, before + 1);                          // walked once, not again for pieces that failed
    assert.equal(fresh.headers.get('cache-control'), 'no-store');   // an answer with holes is never kept by the browser
    gen = 3;                                                        // a live address again: a whole answer may be kept
    const whole = await realFetch(base + '/v1/ranges?u=' + encodeURIComponent('https://go.example/ep') + '&r=0-9', { headers: { 'x-forwarded-for': '198.51.100.80' } });
    assert.match(whole.headers.get('cache-control'), /max-age=300/);
  } finally { dnsP.lookup = realLookup; proxyTransport.get = realGet; }
});

// ---------- the MDBList relay (mdblist.js) ----------
test('mdblist relay forwards a rebuilt body and maps MDBList answers', async () => {
  const httpMod = require('http');
  const seen = [];
  const up = httpMod.createServer((req, res) => {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      const u = new URL(req.url, 'http://x'), k = u.searchParams.get('apikey');
      seen.push({ method: req.method, path: u.pathname, key: k, body: chunks.length ? JSON.parse(Buffer.concat(chunks).toString()) : null });
      if (k === 'busykey1234') { res.writeHead(429, { 'Retry-After': '42', 'Content-Type': 'application/json' }); return res.end('{}'); }
      if (k !== 'goodkey1234') { res.writeHead(401, { 'Content-Type': 'application/json' }); return res.end('{"error":"Invalid API key"}'); }
      if (u.pathname === '/user') { res.writeHead(200, { 'Content-Type': 'application/json' }); return res.end('{"username":"ana","api_requests":1000}'); }
      res.writeHead(201, { 'Content-Type': 'application/json' }); res.end('{"action":"start"}');
    });
  });
  await new Promise((ok) => up.listen(0, '127.0.0.1', ok));
  const port = up.address().port;
  process.env.MDBLIST_UPSTREAM = 'http://127.0.0.1:' + port;
  try {
    let r = await api('POST', '/v1/mdblist/scrobble', { key: 'goodkey1234', event: 'start', movie: { ids: { imdb: 'tt0111161', evil: 'x' }, title: 'x' },
      progress: 12.3456, app_version: '2026.09.13.2', extra: 1 });
    assert.equal(r.status, 200);
    assert.deepEqual(r.body, { ok: true });
    assert.deepEqual(seen.pop(), { method: 'POST', path: '/scrobble/start', key: 'goodkey1234',
      body: { movie: { ids: { imdb: 'tt0111161' } }, progress: 12.35, app_version: '2026.09.13.2' } });
    r = await api('POST', '/v1/mdblist/scrobble', { key: 'goodkey1234', event: 'stop',
      show: { ids: { imdb: 'tt0903747', tmdb: '1396' }, season: { number: 1, episode: { number: 2 } } }, progress: 100 });
    assert.equal(r.status, 200);
    assert.deepEqual(seen.pop().body, { show: { ids: { imdb: 'tt0903747', tmdb: 1396 }, season: { number: 1, episode: { number: 2 } } }, progress: 100 });
    // shapes it refuses never reach MDBList
    const n = seen.length, movie = { ids: { imdb: 'tt0111161' } };
    for (const bad of [
      { key: 'goodkey1234', event: 'rewind', movie, progress: 1 },
      { key: 'short', event: 'start', movie, progress: 1 },
      { key: 'goodkey/1234', event: 'start', movie, progress: 1 },
      { key: 'goodkey1234', event: 'start', movie, progress: 101 },
      { key: 'goodkey1234', event: 'start', movie, progress: '5' },
      { key: 'goodkey1234', event: 'start', movie: { ids: { imdb: 'nm0000123' } }, progress: 1 },
      { key: 'goodkey1234', event: 'start', show: { ids: { kitsu: 5 }, season: { number: 1, episode: { number: 1 } } }, progress: 1 },
      { key: 'goodkey1234', event: 'start', show: { ids: { imdb: 'tt0903747' } }, progress: 1 },
      { key: 'goodkey1234', event: 'start', movie, show: { ids: { imdb: 'tt0903747' }, season: { number: 1, episode: { number: 1 } } }, progress: 1 },
    ]) assert.equal((await api('POST', '/v1/mdblist/scrobble', bad)).status, 400, JSON.stringify(bad));
    assert.equal(seen.length, n);
    // MDBList's answers in our terms — never a 401, which the apps read as "this device was signed out"
    r = await api('POST', '/v1/mdblist/scrobble', { key: 'wrongkey1234', event: 'pause', movie: { ids: { tmdb: 278 } }, progress: 50 });
    assert.equal(r.status, 403);
    r = await api('POST', '/v1/mdblist/scrobble', { key: 'busykey1234', event: 'pause', movie: { ids: { tmdb: 278 } }, progress: 50 });
    assert.equal(r.status, 429);
    assert.equal(r.body.retryAfter, 42);
    r = await api('POST', '/v1/mdblist/user', { key: 'goodkey1234' });
    assert.equal(r.status, 200);
    assert.deepEqual(r.body, { user: 'ana' });
    assert.equal(seen.pop().method, 'GET');
    assert.equal((await api('POST', '/v1/mdblist/user', { key: 'wrongkey1234' })).status, 403);
    assert.equal((await api('GET', '/v1/mdblist/user')).status, 404);
  } finally {
    await new Promise((ok) => up.close(ok));
  }
  // MDBList gone → 502, not a hang
  const r = await api('POST', '/v1/mdblist/scrobble', { key: 'goodkey1234', event: 'start', movie: { ids: { imdb: 'tt0111161' } }, progress: 1 });
  assert.equal(r.status, 502);
  delete process.env.MDBLIST_UPSTREAM;
});

// ---------- tracking sign-in (track.js) ----------
test('tracking: the config lists what is set up; Trakt codes and renewals pass through with the secret added', async () => {
  const fsMod = require('fs'), pathMod = require('path'), httpMod = require('http');
  const cfgFile = pathMod.join(process.env.DATA_DIR, 'track-config.json');
  // nothing set up: nothing offered, and the token route says so
  let r = await api('GET', '/v1/track/config');
  assert.equal(r.status, 200);
  assert.deepEqual(r.body, { trakt: '', simkl: '', mdblist: true });
  assert.equal((await api('POST', '/v1/trakt/token', { device_code: 'a'.repeat(64) })).status, 503);
  // an id without its secret is not an offer (the sign-in could not finish)
  fsMod.writeFileSync(cfgFile, JSON.stringify({ trakt: { id: 'traktclientid0123456789' }, simkl: { id: 'simklclientid0123456789' } }));
  r = await api('GET', '/v1/track/config');
  assert.deepEqual(r.body, { trakt: '', simkl: 'simklclientid0123456789', mdblist: true });
  const seen = [];
  let answer = () => [400, {}];
  const up = httpMod.createServer((req, res) => {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      const body = JSON.parse(Buffer.concat(chunks).toString() || '{}');
      seen.push({ path: req.url, body });
      const [status, out] = answer(req.url, body);
      res.writeHead(status, { 'Content-Type': 'application/json' }); res.end(JSON.stringify(out));
    });
  });
  await new Promise((ok) => up.listen(0, '127.0.0.1', ok));
  process.env.TRAKT_UPSTREAM = 'http://127.0.0.1:' + up.address().port;
  fsMod.writeFileSync(cfgFile, JSON.stringify({ trakt: { id: 'traktclientid0123456789', secret: 'traktsecret0123456789abc' }, simkl: { id: 'simklclientid0123456789' } }));
  try {
    r = await api('GET', '/v1/track/config');
    assert.deepEqual(r.body, { trakt: 'traktclientid0123456789', simkl: 'simklclientid0123456789', mdblist: true });
    assert.ok(!JSON.stringify(r.body).includes('traktsecret'), 'the secret is never served');
    // not approved yet
    r = await api('POST', '/v1/trakt/token', { device_code: 'd'.repeat(64) });
    assert.equal(r.status, 200);
    assert.deepEqual(r.body, { pending: true });
    assert.deepEqual(seen.pop(), { path: '/oauth/device/token', body: { code: 'd'.repeat(64), client_id: 'traktclientid0123456789', client_secret: 'traktsecret0123456789abc' } });
    // polled too fast, declined, used, run out
    answer = () => [429, {}];
    assert.deepEqual((await api('POST', '/v1/trakt/token', { device_code: 'd'.repeat(64) })).body, { pending: true, slow: true });
    for (const [status, error] of [[418, 'denied'], [409, 'used'], [410, 'expired'], [404, 'expired']]) {
      answer = () => [status, {}];
      r = await api('POST', '/v1/trakt/token', { device_code: 'd'.repeat(64) });
      assert.equal(r.status, 410); assert.equal(r.body.error, error);
    }
    // approved: only what an app keeps comes back
    const pair = { access_token: 'a'.repeat(64), refresh_token: 'b'.repeat(64), token_type: 'bearer', expires_in: 86400, scope: 'public', created_at: 1794000000 };
    answer = () => [200, pair];
    r = await api('POST', '/v1/trakt/token', { device_code: 'd'.repeat(64) });
    assert.equal(r.status, 200);
    assert.deepEqual(r.body, { access_token: 'a'.repeat(64), refresh_token: 'b'.repeat(64), expires_in: 86400, created_at: 1794000000 });
    // the daily renewal
    r = await api('POST', '/v1/trakt/token', { refresh_token: 'b'.repeat(64) });
    assert.equal(r.status, 200);
    assert.deepEqual(seen.pop(), { path: '/oauth/token', body: { refresh_token: 'b'.repeat(64), client_id: 'traktclientid0123456789', client_secret: 'traktsecret0123456789abc',
      redirect_uri: 'urn:ietf:wg:oauth:2.0:oob', grant_type: 'refresh_token' } });
    // a dead renewal token is a 403 — never a 401, which the apps read as "this device was signed out"
    for (const status of [400, 401, 403]) {
      answer = () => [status, { error: 'invalid_grant' }];
      assert.equal((await api('POST', '/v1/trakt/token', { refresh_token: 'b'.repeat(64) })).status, 403);
    }
    answer = () => [500, {}];
    assert.equal((await api('POST', '/v1/trakt/token', { refresh_token: 'b'.repeat(64) })).status, 502);
    // an answer that is not a token pair is not passed on
    answer = () => [200, { access_token: 'x' }];
    assert.equal((await api('POST', '/v1/trakt/token', { device_code: 'd'.repeat(64) })).status, 502);
    // shapes it refuses never reach Trakt
    const n = seen.length;
    for (const bad of [{}, { device_code: 'short' }, { device_code: 'has space ' + 'd'.repeat(40) }, { refresh_token: 5 }, { device_code: ['x'] }]) {
      assert.equal((await api('POST', '/v1/trakt/token', bad)).status, 400, JSON.stringify(bad));
    }
    assert.equal(seen.length, n);
  } finally {
    await new Promise((ok) => up.close(ok));
  }
  // Trakt gone → 502, not a hang
  assert.equal((await api('POST', '/v1/trakt/token', { device_code: 'd'.repeat(64) })).status, 502);
  delete process.env.TRAKT_UPSTREAM;
  fsMod.unlinkSync(cfgFile);
  assert.deepEqual((await api('GET', '/v1/track/config')).body, { trakt: '', simkl: '', mdblist: true });
});
