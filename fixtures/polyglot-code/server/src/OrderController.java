package com.example.orders;

import java.util.List;

public class OrderController {
    public String loadOrder(String orderId) {
        OrderService service = new OrderService();
        return service.fetch(orderId);
    }
}

class OrderService {
    public String fetch(String orderId) {
        return orderId;
    }
}
