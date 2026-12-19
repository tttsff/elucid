package dev.engine.fixture.spring;

import java.util.List;
import org.springframework.stereotype.Service;

@Service
public class OrderService {
    private final OrderRepository repository;
    private final ExternalClient external;

    public OrderService(OrderRepository repository, ExternalClient external) {
        this.repository = repository;
        this.external = external;
    }

    public List<Order> list() {
        List<Order> orders = repository.findAll();
        external.ping();
        return orders;
    }
}
