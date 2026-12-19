// Minimal QMP client: node qmp.js <execute> [json-args] [port]
const net = require('net');
const [cmd, argsJson, portArg] = process.argv.slice(2);
const port = parseInt(portArg || '4444', 10);
const sock = net.connect(port, '127.0.0.1');
let buf = '';
let step = 0;
let timer = setTimeout(() => { console.error('timeout'); process.exit(2); }, 10000);
function done(code) { try { sock.end(); } catch {} clearTimeout(timer); process.exit(code); }
sock.on('data', (d) => {
  buf += d.toString();
  let idx;
  while ((idx = buf.indexOf('\n')) >= 0) {
    const line = buf.slice(0, idx).trim();
    buf = buf.slice(idx + 1);
    if (!line) continue;
    let msg; try { msg = JSON.parse(line); } catch { continue; }
    if (step === 0 && msg.QMP) {
      step = 1;
      sock.write(JSON.stringify({ execute: 'qmp_capabilities' }) + '\r\n');
      continue;
    }
    if (step === 1 && ('return' in msg || 'error' in msg)) {
      step = 2;
      if (cmd) sock.write(JSON.stringify({ execute: cmd, arguments: argsJson ? JSON.parse(argsJson) : {} }) + '\r\n');
      else { console.log(line); done(0); }
      continue;
    }
    if (step === 2) { console.log(line); done('error' in msg ? 1 : 0); }
  }
});
sock.on('error', (e) => { console.error(e.message); done(1); });
