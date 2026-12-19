export type CartItem = { id: string; quantity: number };

export function loadCartFromStore(cartId: string) {
  return { id: cartId, items: [] as CartItem[] };
}
