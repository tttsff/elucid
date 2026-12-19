import { loadCartFromStore } from "./cart-store";
import { sendOrderToService } from "./orders";

export function getCart(cartId: string) {
  return loadCartFromStore(cartId);
}

export function checkoutCart(cartId: string) {
  const cart = getCart(cartId);
  return sendOrderToService(cart);
}

export function removeCartItem(cartId: string, itemId: string) {
  const cart = getCart(cartId);
  return cart.items.filter((item) => item.id !== itemId);
}
