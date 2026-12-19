import { Order, sendOrder } from './orders'

export function shipOrder(id: string): Order {
  return sendOrder(id)
}
