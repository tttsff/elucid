package dev.engine.fixture.spring;

import java.util.List;
import org.springframework.jdbc.core.JdbcTemplate;
import org.springframework.stereotype.Repository;

@Repository
public class OrderRepository {
    private final JdbcTemplate jdbc;

    public OrderRepository(JdbcTemplate jdbc) {
        this.jdbc = jdbc;
    }

    public List<Order> findAll() {
        return jdbc.query(
            "SELECT id, name FROM orders ORDER BY id",
            (rows, row) -> new Order(rows.getInt("id"), rows.getString("name"))
        );
    }
}
