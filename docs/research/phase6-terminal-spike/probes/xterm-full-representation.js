import { Terminal } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';
const write = (term, data) => new Promise((resolve) => term.write(data, resolve));
const makeTerminal = (id) => { const term = new Terminal({ cols: 80, rows: 6, allowProposedApi: true }); term.open(document.getElementById(id)); return term; };
const bufferState = (term, which) => {
  const buffer = which === 'normal' ? term.buffer.normal : term.buffer.alternate;
  const lines = [];
  for (let y = 0; y < buffer.length; y++) lines.push(buffer.getLine(y)?.translateToString(false) ?? '');
  return { lines, cursorX: buffer.cursorX, cursorY: buffer.cursorY };
};
const equal = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const originalInput = '\x1b[31mPRIMARY-MARKER\x1b[0m\r\n\x1b[2;3H\x1b[?47h\x1b[2;3H\x1b[1mALTERNATE-MARKER\x1b[0m\x1b[4;5H';
const cases = [
  { name: 'alt-active', file: 'full-alt-active.bin', active: 'alternate', suffix: '' },
  { name: 'primary-active', file: 'full-primary-active.bin', active: 'normal', suffix: '\x1b[?47l\x1b[2;3H' },
];
const reports = [];
for (const item of cases) {
  document.getElementById('result').textContent = 'CASE ' + item.name;
  const oracle = makeTerminal('oracle');
  const restored = makeTerminal('restored');
  await write(oracle, originalInput + item.suffix);
  const canonical = new Uint8Array(await (await fetch('/' + item.file)).arrayBuffer());
  await write(restored, canonical);
  const checks = {};
  for (const which of ['normal', 'alternate']) checks[which + 'Buffer'] = equal(bufferState(oracle, which), bufferState(restored, which));
  checks.activeScreen = oracle.buffer.active.type === restored.buffer.active.type && restored.buffer.active.type === item.active;
  checks.publicModes = equal(oracle.modes, restored.modes);
  const pass = Object.values(checks).every(Boolean);
  reports.push({ name: item.name, pass, checks,
    oracle: { normal: bufferState(oracle, 'normal'), alternate: bufferState(oracle, 'alternate'), active: oracle.buffer.active.type, modes: oracle.modes },
    restored: { normal: bufferState(restored, 'normal'), alternate: bufferState(restored, 'alternate'), active: restored.buffer.active.type, modes: restored.modes },
  });
  oracle.dispose(); restored.dispose();
}
const pass = reports.every((r) => r.pass);
document.getElementById('result').textContent = JSON.stringify({ pass, reports }, null, 2);
document.body.dataset.status = pass ? 'PASS' : 'FAIL';
