import { checkoutCart } from "./cart";

export function CheckoutButton({ cartId }: { cartId: string }) {
  return <button onClick={() => checkoutCart(cartId)}>Checkout</button>;
}
