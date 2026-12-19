import { chromium } from 'playwright';

const url = process.argv[2];
if (!url) {
  console.error('usage: node e2e/click.mjs <url>');
  process.exit(1);
}

let browser;
try {
  browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(url, { waitUntil: 'domcontentloaded' });

  const responsePromise = page.waitForResponse(
    (response) =>
      response.request().method() === 'GET' &&
      new URL(response.url()).pathname.endsWith('/api/orders/1'),
  );
  await page.getByRole('button', { name: 'Load order' }).click();
  const response = await responsePromise;
  if (!response.ok()) {
    throw new Error(`order API returned ${response.status()}`);
  }
  const order = await response.json();
  await page.waitForFunction(
    (expected) =>
      document.querySelector('[data-testid="order-total"]')?.textContent?.trim() ===
      String(expected),
    order.total,
    { timeout: 5000 },
  );
  await page.waitForTimeout(1200);
  console.log('ok');
} catch (error) {
  console.error(error);
  process.exitCode = 1;
} finally {
  await browser?.close();
}
