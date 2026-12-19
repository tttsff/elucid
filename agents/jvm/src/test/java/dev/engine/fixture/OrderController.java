package dev.engine.fixture;

/** Synthetic controller whose handle method is visible in method frames. */
public final class OrderController {
    private final OrderService orders = new OrderService();

    public String handle(String id) {
        return orders.findOrder(id);
    }
}
