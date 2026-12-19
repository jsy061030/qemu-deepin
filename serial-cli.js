// node serial-cli.js <port> <sendfile|-> [waitMs]
// Sends characters slowly so the emulated 16550 UART FIFO doesn't drop bytes.
const net = require('net');
const fs = require('fs');
const port = parseInt(process.argv[2] || '5517', 10);
const arg = process.argv[3] || '-';
const waitMs = parseInt(process.argv[4] || '3000', 10);
const text = arg === '-' ? '' : fs.readFileSync(arg, 'utf8');
const sock = net.connect(port, '127.0.0.1');
let buf = '';
let sent = false;
sock.on('connect', () => {
  setTimeout(async () => {
    if (text) {
      for (const ch of text) {
        sock.write(ch);
        await new Promise(r => setTimeout(r, ch === '\n' ? 90 : 15));
      }
    }
    sent = true;
    setTimeout(() => {
      process.stdout.write(buf.replace(/\x1b\[[0-9;?]*[A-Za-z]/g, ''));
      sock.end();
      process.exit(0);
    }, waitMs);
  }, 300);
});
sock.on('data', d => { buf += d.toString('utf8'); });
sock.on('error', e => { console.error('ERR', e.message); process.exit(1); });
setTimeout(() => { console.error('timeout; got: ' + buf.slice(-300)); process.exit(2); }, waitMs + 30000);

