import { chromium } from 'playwright';

const previewUrl = process.argv[2];
if (!previewUrl) {
  console.error('usage: node e2e/onboarding.mjs <preview-url>');
  process.exit(1);
}

const browser = await chromium.launch();
try {
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(String(error)));
  await page.goto(previewUrl, { waitUntil: 'domcontentloaded' });
  const button = page.getByRole('button', { name: 'Load orders' });
  await button.waitFor({ timeout: 30_000 });
  await button.click();
  await page.getByText('Status: loaded').waitFor({ timeout: 30_000 });
  const rows = await page.locator('li').allTextContents();
  if (!rows.some((row) => row.includes('Ada'))) {
    throw new Error(`orders did not render: ${JSON.stringify(rows)}`);
  }
  await page.waitForTimeout(1_500);
  if (errors.length > 0) {
    throw new Error(`page errors: ${errors.join('; ')}`);
  }
  console.log('ok');
} finally {
  await browser.close();
}
