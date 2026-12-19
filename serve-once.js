const net = require('net');
const fs = require('fs');
const file = process.argv[2];
const port = parseInt(process.argv[3] || '18080', 10);
const srv = net.createServer((sock) => {
  const data = fs.readFileSync(file);
  sock.end(data, () => { try { srv.close(); } catch {} setTimeout(() => process.exit(0), 100); });
});
srv.on('error', (e) => { console.error(e.message); process.exit(1); });
srv.listen(port, '127.0.0.1', () => console.log('listening ' + port));
setTimeout(() => process.exit(0), 60000);
