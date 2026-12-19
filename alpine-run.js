// Usage: node alpine-run.js <cmds-file>
// Boot Alpine x86_64 (WHPX) with overlay.qcow2 attached as /dev/vda, log in as root,
// run each line of cmds-file as a shell command, print the cleaned transcript.
const { spawn } = require('child_process');
const net = require('net');
const path = require('path');
const fs = require('fs');

const DIR = __dirname;
const QEMU = 'C:/Binaries/msys2/ucrt64/bin/qemu-system-x86_64.exe';
const SERIAL_PORT = 5514;
const fwd = (p) => p.replace(/\\/g, '/');
const cmdsFile = process.argv[2] || path.join(DIR, 'cmds.txt');
const cmds = fs.readFileSync(cmdsFile, 'utf8').split(/\r?\n/).map(s => s.trim()).filter(s => s && !s.startsWith('#'));

const args = [
  '-name', 'deepin-alpine-run',
  '-accel', 'whpx', '-machine', 'q35', '-cpu', 'max', '-smp', '4', '-m', '2048',
  '-display', 'none', '-monitor', 'none',
  '-chardev', `socket,id=ser0,host=127.0.0.1,port=${SERIAL_PORT},server=on,wait=off`,
  '-serial', 'chardev:ser0',
  '-kernel', fwd(path.join(DIR, 'boot', 'vmlinuz-virt')),
  '-initrd', fwd(path.join(DIR, 'boot', 'initramfs-virt')),
  '-append', 'modules=loop,squashfs,sd-mod,usb-storage console=ttyS0',
  '-drive', `file=${fwd(path.join(DIR, 'overlay.qcow2'))},format=qcow2,if=virtio,cache=unsafe`,
  '-netdev', 'user,id=n0', '-device', 'virtio-net-pci,netdev=n0',
  '-cdrom', fwd(path.join(DIR, 'iso', 'alpine-virt-3.25.1-x86_64.iso')),
];
const q = spawn(QEMU, args, { stdio: ['ignore', 'pipe', 'pipe'] });
let qerr = '';
q.stderr.on('data', d => { qerr += d.toString(); });

let sock = null, buf = '';
const waiters = [];
function onData(chunk) {
  const s = chunk.toString('utf8');
  buf += s;
  for (let i = waiters.length - 1; i >= 0; i--) {
    if (waiters[i].re.test(buf)) {
      const w = waiters.splice(i, 1)[0];
      clearTimeout(w.timer); w.resolve(buf);
    }
  }
}
function connect(retries = 40) {
  return new Promise((resolve, reject) => {
    const tryOnce = (n) => {
      const s = net.connect(SERIAL_PORT, '127.0.0.1');
      s.once('connect', () => { sock = s; s.on('data', onData); resolve(); });
      s.once('error', () => { s.destroy(); if (n <= 0) reject(new Error('serial connect failed')); else setTimeout(() => tryOnce(n - 1), 250); });
    };
    tryOnce(retries);
  });
}
function waitFor(re, timeoutMs = 20000) {
  return new Promise((resolve, reject) => {
    if (re.test(buf)) return resolve(buf);
    const w = { re, resolve };
    w.timer = setTimeout(() => { const i = waiters.indexOf(w); if (i >= 0) waiters.splice(i, 1); reject(new Error('timeout waiting for ' + re)); }, timeoutMs);
    waiters.push(w);
  });
}
const send = (t) => sock.write(t);
const sleep = (ms) => new Promise(r => setTimeout(r, ms));
const clean = (s) => s.replace(/\x1b\[[0-9;?]*[A-Za-z]/g, '').replace(/\r/g, '');

(async () => {
  await connect();
  await waitFor(/login:/, 60000);
  send('root\n');
  await waitFor(/# \x1b\[6n\s*$|localhost:~#\s*$/, 20000);
  await sleep(300);
  const transcript = [];
  for (let idx = 0; idx < cmds.length; idx++) {
    const c = cmds[idx];
    buf = '';
    send(c + '\n');
    // each command: give it a timeout; for long commands allow 30s
    const to = /tar |nc |find /.test(c) ? 45000 : 15000;
    try {
      await waitFor(new RegExp('(?:#|~)\\s*(?:\\x1b\\[6n)?\\s*$'), to);
    } catch (e) {
      transcript.push('### TIMEOUT: ' + c + ' | tail: ' + clean(buf).slice(-500));
      break;
    }
    await sleep(150);
    transcript.push(clean(buf));
  }
  send('poweroff -f\n');
  await sleep(1500);
  try { q.kill('SIGKILL'); } catch {}
  console.log('===== TRANSCRIPT =====');
  console.log(transcript.join('\n-----\n'));
  if (qerr.trim()) console.log('===== QEMU STDERR =====\n' + qerr.slice(0, 600));
  process.exit(0);
})().catch(async (e) => {
  console.error('FAIL:', e.message, '\nqerr:', qerr.slice(0, 500));
  try { q.kill('SIGKILL'); } catch {}
  process.exit(1);
});
