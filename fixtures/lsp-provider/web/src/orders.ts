export interface Order {
  id: string
}

export function sendOrder(id: string): Order {
  return { id: id.trim() }
}
