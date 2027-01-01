'use strict';
// Framework-free of Elucid tracing code. Elucid's Node adapter records the
// request and the database call without anything in this file.

const express = require('express');
const { Pool } = require('pg');

const pool = new Pool({
  connectionString: process.env.DATABASE_URL ?? 'postgres://app:app@127.0.0.1/app',
});
const app = express();

async function seed() {
  await pool.query(`
    CREATE TABLE IF NOT EXISTS orders (
      id INTEGER PRIMARY KEY,
      item TEXT NOT NULL
    )
  `);
  await pool.query(
    "INSERT INTO orders (id, item) VALUES (1, 'Espresso') ON CONFLICT (id) DO NOTHING",
  );
}

app.get('/', (_request, response) => {
  response.type('text').send('node-sql');
});

app.get('/health', (_request, response) => {
  response.type('text').send('ok');
});

app.get('/orders/:id', async (request, response) => {
  const result = await pool.query('SELECT id, item FROM orders WHERE id = $1', [
    request.params.id,
  ]);
  response.json(result.rows[0] ?? null);
});

app.get('/error', async (_request, response) => {
  try {
    await pool.query("SELECT * FROM missing WHERE secret = 'hunter2'");
    response.json({ ok: true });
  } catch (error) {
    response.status(500).json({ error: error.message });
  }
});

seed()
  .then(() => {
const server = app.listen(process.env.PORT, '127.0.0.1', () => {
  const address = server.address();
  const port = typeof address === 'object' && address ? address.port : process.env.PORT;
  console.log(`node-sql listening on http://127.0.0.1:${port}`);
});
  })
  .catch((error) => {
    console.error(error);
    process.exit(1);
  });
