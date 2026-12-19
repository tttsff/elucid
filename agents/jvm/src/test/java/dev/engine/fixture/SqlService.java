package dev.engine.fixture;

import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.Statement;

/** JDBC call so the upstream agent emits a SQL span alongside app method spans. */
public final class SqlService {
    public static int count() throws Exception {
        try (Connection connection = DriverManager.getConnection(
                "jdbc:h2:mem:enginejvm;DB_CLOSE_DELAY=-1", "sa", "");
            Statement statement = connection.createStatement()) {
            statement.execute("CREATE TABLE IF NOT EXISTS orders (id INT PRIMARY KEY, name VARCHAR(64))");
            statement.execute("MERGE INTO orders KEY(id) VALUES (1, 'Ada')");
            try (PreparedStatement query = connection.prepareStatement("SELECT name FROM orders WHERE id = ?")) {
                query.setInt(1, 1);
                try (ResultSet rows = query.executeQuery()) {
                    return rows.next() ? 1 : 0;
                }
            }
        }
    }
}
