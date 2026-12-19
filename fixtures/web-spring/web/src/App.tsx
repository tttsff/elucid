import { useState } from 'react'

type Order = {
  id: number
  name: string
}

export function App() {
  const [orders, setOrders] = useState<Order[]>([])
  const [status, setStatus] = useState('idle')

  async function loadOrders() {
    setStatus('loading')
    const response = await fetch('/api/orders')
    if (!response.ok) {
      setStatus('failed')
      return
    }
    const payload = (await response.json()) as Order[]
    setOrders(payload)
    setStatus('loaded')
  }

  return (
    <main className="orders">
      <h1>Engine orders</h1>
      <p className="status">Status: {status}</p>
      <button type="button" onClick={loadOrders}>
        Load orders
      </button>
      <ul>
        {orders.map((order) => (
          <li key={order.id}>
            {order.id}: {order.name}
          </li>
        ))}
      </ul>
    </main>
  )
}
