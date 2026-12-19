const status = document.querySelector<HTMLParagraphElement>('#status');
const form = document.querySelector<HTMLFormElement>('#customer-form');
const customer = document.querySelector<HTMLInputElement>('#customer');

function setStatus(text: string): void {
  if (status) status.textContent = text;
}

async function loadCustomer(name: string): Promise<void> {
  const response = await fetch('/api/customer', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ name }),
  });
  if (!response.ok) {
    throw new Error(`customer request failed: ${response.status}`);
  }
  const payload = (await response.json()) as { ok: boolean; name: string };
  setStatus(payload.ok ? `saved ${payload.name}` : 'save failed');
}

function openDetailsView(): void {
  history.pushState({ view: 'details' }, '', '/details');
  setStatus('details');
}

function echoOnce(): void {
  const scheme = window.location.protocol === 'https:' ? 'wss' : 'ws';
  const socket = new WebSocket(`${scheme}://${window.location.host}/socket`);
  socket.addEventListener('open', () => socket.send('fixture ping'));
  socket.addEventListener('message', (event) => {
    setStatus(`socket echoed ${String(event.data)}`);
    socket.close();
  });
}

function xhrCustomer(): void {
  const request = new XMLHttpRequest();
  request.open('POST', '/api/customer');
  request.setRequestHeader('content-type', 'application/json');
  request.addEventListener('loadend', () => {
    setStatus(`xhr status ${request.status}`);
  });
  request.send(JSON.stringify({ name: 'xhr-customer' }));
}

function logConsoleError(): void {
  console.error('generic fixture console error');
}

function throwWindowError(): void {
  setTimeout(() => {
    throw new Error('generic fixture window error');
  }, 0);
}

function rejectPromise(): void {
  void Promise.reject(new Error('generic fixture unhandled rejection'));
}

function fetchCrossOrigin(): void {
  void fetch('http://127.0.0.1:9/cross-origin').catch(() => {
    setStatus('cross-origin fetch finished');
  });
}

function fetchRedirectCrossOrigin(): void {
  void fetch('/redirect-cross-origin').catch(() => {
    setStatus('redirect cross-origin fetch finished');
  });
}

function xhrRedirectCrossOrigin(): void {
  const request = new XMLHttpRequest();
  request.open('POST', '/redirect-cross-origin');
  request.setRequestHeader('content-type', 'application/json');
  request.send('{}');
}

function leavePage(): void {
  window.location.assign('/left');
}

form?.addEventListener('submit', (event) => {
  event.preventDefault();
  void loadCustomer(customer?.value ?? '');
});
document.querySelector('#open-details')?.addEventListener('click', openDetailsView);
document.querySelector('#echo-socket')?.addEventListener('click', echoOnce);
document.querySelector('#xhr-customer')?.addEventListener('click', xhrCustomer);
document.querySelector('#console-error')?.addEventListener('click', logConsoleError);
document.querySelector('#throw-error')?.addEventListener('click', throwWindowError);
document.querySelector('#reject-promise')?.addEventListener('click', rejectPromise);
document.querySelector('#fetch-cross-origin')?.addEventListener('click', fetchCrossOrigin);
document
  .querySelector('#fetch-redirect-cross-origin')
  ?.addEventListener('click', fetchRedirectCrossOrigin);
document
  .querySelector('#xhr-redirect-cross-origin')
  ?.addEventListener('click', xhrRedirectCrossOrigin);
document.querySelector('#leave-page')?.addEventListener('click', leavePage);
