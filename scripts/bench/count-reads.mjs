// Counts what a client asks of the service, to see what a screen costs. Shows paths, sizes and
// durations, never content.
//
//   node scripts/bench/count-reads.mjs <port to listen on> <port of a TEST service> [seconds]
//
// Then start the app with `--url http://127.0.0.1:<port to listen on> --token <its token>`, through
// `scripts/drive-hidden.ps1`. Never put it in front of the service the person works with. What to
// expect (debug build, a big task on screen): nothing but `/info` at rest, 2 reads for each event of
// another task. The tests of `honeypot-client` (`cache/tests/reads.rs`) hold the same counts.

import http from 'node:http';
import net from 'node:net';

const [port, target, seconds = '15'] = process.argv.slice(2);
if (!port || !target) {
  console.error('usage: count-reads.mjs <port> <port of the service> [seconds]');
  process.exit(2);
}

const agent = new http.Agent({ keepAlive: true });
const shorten = (url) => url.replace(/^\/api\/v1/, '').split('?')[0].replace(/([0-9a-f]{8})-[0-9a-f-]{27}/g, '$1');
let seen = new Map();
let events = 0;

const server = http.createServer((ask, answer) => {
  const began = performance.now();
  const options = { host: '127.0.0.1', port: Number(target), path: ask.url, method: ask.method, headers: ask.headers, agent };
  const passed = http.request(options, (from) => {
    let size = 0;
    answer.writeHead(from.statusCode, from.headers);
    from.on('data', (part) => {
      size += part.length;
      answer.write(part);
    });
    from.on('end', () => {
      answer.end();
      const key = `${ask.method} ${shorten(ask.url)}`;
      const row = seen.get(key) ?? { times: 0, size: 0, longest: 0 };
      seen.set(key, { times: row.times + 1, size: row.size + size, longest: Math.max(row.longest, performance.now() - began) });
    });
  });
  passed.on('error', () => answer.writeHead(502).end());
  ask.pipe(passed);
});

// The live events.
server.on('upgrade', (ask, client) => {
  const service = net.connect(Number(target), '127.0.0.1', () => {
    const headers = Object.entries(ask.headers).map(([name, value]) => `${name}: ${value}`);
    service.write(`${ask.method} ${ask.url} HTTP/1.1\r\n${headers.join('\r\n')}\r\n\r\n`);
    service.pipe(client);
    client.pipe(service);
  });
  service.on('data', (part) => (events += part.toString('latin1').split('"type":"changed"').length - 1));
  service.on('error', () => client.destroy());
  client.on('error', () => service.destroy());
});

server.listen(Number(port), '127.0.0.1');
setInterval(() => {
  const rows = [...seen].sort((a, b) => b[1].times - a[1].times);
  const total = rows.reduce((sum, [, row]) => ({ times: sum.times + row.times, size: sum.size + row.size }), { times: 0, size: 0 });
  console.log(`\n${total.times} requests, ${(total.size / 1000).toFixed(0)} KB, ${events} events in ${seconds} s`);
  for (const [key, row] of rows.slice(0, 15)) {
    console.log(`  ${String(row.times).padStart(4)} x ${key}  ${(row.size / 1000).toFixed(0)} KB, longest ${row.longest.toFixed(0)} ms`);
  }
  seen = new Map();
  events = 0;
}, Number(seconds) * 1000);
