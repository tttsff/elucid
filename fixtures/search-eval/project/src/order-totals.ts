import type { CartItem } from "./cart-store";

export function calculateOrderTotal(items: CartItem[]) {
  return items.reduce((total, item) => total + item.quantity, 0);
}
