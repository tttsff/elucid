# Checkout flow

The cart is loaded from storage, then checkoutCart sends it to the order service.
The order service uses OrderClient.createOrder and persists the order in the
orders table. The order total is calculated by calculateOrderTotal.
