package dev.engine.fixture;

import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpServer;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;

/** Framework-free JVM fixture used by the extension's integration tests. */
public final class FixtureApp {
    private FixtureApp() {}

    public static void main(String[] args) throws Exception {
        int port = args.length > 0 ? Integer.parseInt(args[0]) : 0;
        HttpServer server = HttpServer.create(new InetSocketAddress("127.0.0.1", port), 0);
        OrderController orders = new OrderController();
        CapsService caps = new CapsService();
        server.createContext("/method", exchange -> {
            orders.handle("42");
            respond(exchange, 200, "{\"ok\":true}");
        });
        server.createContext("/error", exchange -> {
            try {
                new OrderService().fail();
            } catch (RuntimeException expected) {
                // The test observes the failed span.
            }
            respond(exchange, 500, "{\"ok\":false}");
        });
        server.createContext("/sql", exchange -> {
            try {
                respond(exchange, 200, "{\"rows\":" + SqlService.count() + "}");
            } catch (Exception error) {
                respond(exchange, 500, "{\"ok\":false}");
            }
        });
        server.createContext("/caps", exchange -> {
            String query = exchange.getRequestURI().getQuery();
            if (query != null && query.contains("mode=depth")) {
                caps.recursive(6);
            } else {
                caps.one();
                caps.two();
                caps.three();
            }
            respond(exchange, 200, "{\"ok\":true}");
        });
        server.createContext("/health", exchange -> respond(exchange, 200, "ok"));
        server.start();
        System.out.println("READY " + server.getAddress().getPort());
        System.out.flush();
    }

    private static void respond(HttpExchange exchange, int status, String body) throws IOException {
        byte[] bytes = body.getBytes(StandardCharsets.UTF_8);
        exchange.getResponseHeaders().add("content-type", "application/json");
        exchange.sendResponseHeaders(status, bytes.length);
        exchange.getResponseBody().write(bytes);
        exchange.close();
    }
}
