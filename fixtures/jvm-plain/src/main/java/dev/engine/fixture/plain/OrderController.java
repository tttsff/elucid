package dev.engine.fixture.plain;

/** Application controller with a method span and call chain. */
public final class OrderController {
    private final OrderService orders = new OrderService();

    public String handle(String id) {
        return orders.findOrder(id);
    }
}
