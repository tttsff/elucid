import { Terminal } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';

document.getElementById('result').textContent = 'START';
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const write = (term, data) => new Promise((resolve) => term.write(data, resolve));
const makeTerminal = (id) => {
  const term = new Terminal({ cols: 80, rows: 24, allowProposedApi: true });
  term.open(document.getElementById(id));
  const data = [];
  term.onData((value) => data.push(value));
  return { term, data };
};
const control = makeTerminal('one');
const protectedTerm = makeTerminal('two');
const registrations = [];
const consumeCsi = (prefix, finalSymbol, intermediates = '') => {
  registrations.push(protectedTerm.term.parser.registerCsiHandler({ prefix, intermediates, final: finalSymbol }, () => true));
};
consumeCsi('', 'c');       // DA1
consumeCsi('>', 'c');       // DA2
consumeCsi('', 'n');        // DSR / CPR
consumeCsi('?', 'p', '$');  // DECRQM
consumeCsi('>', 'q');       // XTVERSION (xterm itself does not answer)
const oscResults = [];
const registerOscQueryHandler = (ident) => {
  registrations.push(protectedTerm.term.parser.registerOscHandler(ident, (data) => {
    const isQuery = ident === 4 ? data.endsWith(';?') : data === '?';
    oscResults.push({ ident, data, consumed: isQuery });
    return isQuery;
  }));
};
[4, 10, 11].forEach(registerOscQueryHandler);
registrations.push(protectedTerm.term.parser.registerDcsHandler({ intermediates: '$', final: 'q' }, () => true));

document.getElementById('result').textContent = 'REGISTERED';
const queries = [
  ['DA1', '\x1b[c'],
  ['DA2', '\x1b[>c'],
  ['DSR', '\x1b[6n'],
  ['DECRQM', '\x1b[?25$p'],
  ['DECRQSS', '\x1bP$qm\x1b\\'],
  ['XTVERSION', '\x1b[>q'],
  ['OSC4-query', '\x1b]4;1;?\x1b\\'],
  ['OSC10-query', '\x1b]10;?\x1b\\'],
  ['OSC11-query', '\x1b]11;?\x1b\\'],
];
const results = [];
for (const [name, sequence] of queries) {
  document.getElementById('result').textContent = 'QUERY ' + name;
  control.data.length = 0;
  protectedTerm.data.length = 0;
  await write(control.term, sequence);
  await write(protectedTerm.term, sequence);
  await sleep(30);
  results.push({ name, controlReplies: [...control.data], protectedReplies: [...protectedTerm.data] });
}
document.getElementById('result').textContent = 'KEYBOARD';
control.data.length = 0;
protectedTerm.data.length = 0;
protectedTerm.term.input('Z', true);
await sleep(30);
const keyboardReplies = [...protectedTerm.data];
await write(protectedTerm.term, '\x1b]4;2;rgb:12/34/56\x1b\\');
await write(protectedTerm.term, '\x1b]10;rgb:01/02/03\x1b\\');
await write(protectedTerm.term, '\x1b]11;rgb:04/05/06\x1b\\');
await sleep(30);

const pass = results.every((r) => r.protectedReplies.length === 0)
  && results.find((r) => r.name === 'DA1').controlReplies.length > 0
  && results.find((r) => r.name === 'DSR').controlReplies.length > 0
  && results.find((r) => r.name === 'DECRQM').controlReplies.length > 0
  && results.find((r) => r.name === 'DECRQSS').controlReplies.length > 0
  && results.find((r) => r.name === 'XTVERSION').controlReplies.length === 0
  && keyboardReplies.includes('Z')
  && oscResults.some((r) => r.ident === 4 && r.data === '2;rgb:12/34/56' && !r.consumed)
  && oscResults.some((r) => r.ident === 10 && r.data === 'rgb:01/02/03' && !r.consumed)
  && oscResults.some((r) => r.ident === 11 && r.data === 'rgb:04/05/06' && !r.consumed);
const report = { pass, results, keyboardReplies, oscResults };
document.getElementById('result').textContent = JSON.stringify(report, null, 2);
document.body.dataset.status = pass ? 'PASS' : 'FAIL';
control.term.dispose();
protectedTerm.term.dispose();
