import { useState } from 'react';

type Order = {
  id: number;
  item: string;
  total: number;
};

export function App() {
  const [total, setTotal] = useState<string>('—');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function loadOrder() {
    setLoading(true);
    setError(null);
    try {
      const response = await fetch('/api/orders/1');
      if (!response.ok) {
        throw new Error(`Order request failed with ${response.status}`);
      }
      const order = (await response.json()) as Order;
      setTotal(String(order.total));
    } catch (cause) {
      setTotal('—');
      setError(cause instanceof Error ? cause.message : 'Could not load the order');
    } finally {
      setLoading(false);
    }
  }

  return (
    <main className="page">
      <section className="card" aria-labelledby="fixture-title">
        <p className="eyebrow">Universal Engine · web-sql reference</p>
        <h1 id="fixture-title">One click, four layers.</h1>
        <p className="lede">
          A React button calls a Node API, the API queries SQLite, and Engine should
          follow the request from the browser down to the data.
        </p>

        <div className="controls">
          <button
            className="primary"
            type="button"
            onClick={loadOrder}
            disabled={loading}
          >
            {loading ? 'Loading…' : 'Load order'}
          </button>
          <span className="hint">Deterministic local order · no external services</span>
        </div>

        <dl className="total-card">
          <div>
            <dt>Order total</dt>
            <dd data-testid="order-total">{total}</dd>
          </div>
          <div>
            <dt>Source</dt>
            <dd>SQLite · orders</dd>
          </div>
        </dl>

        {error ? (
          <p className="error" role="alert">
            {error}
          </p>
        ) : (
          <p className="status" aria-live="polite">
            {loading ? 'Calling /api/orders/1…' : 'Ready for a request.'}
          </p>
        )}
      </section>
    </main>
  );
}
