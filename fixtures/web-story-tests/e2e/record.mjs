import { chromium } from 'playwright'

const previewUrl = process.argv[2]
if (!previewUrl) {
  console.error('usage: node e2e/record.mjs <preview-url>')
  process.exit(1)
}

const browser = await chromium.launch()
const page = await browser.newPage()
await page.goto(previewUrl)
await page.getByLabel('Customer name').fill('Ada Lovelace')
await page.waitForTimeout(1200)
await page.getByRole('button', { name: 'Save customer' }).click()
await page.getByText('Saved Ada Lovelace').waitFor()
await page.waitForTimeout(1200)
await browser.close()
console.log('ok')
