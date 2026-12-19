import { orderClient } from "./order-client";

export function sendOrderToService(cart: { id: string; items: unknown[] }) {
  return orderClient.createOrder({ cartId: cart.id, items: cart.items });
}
