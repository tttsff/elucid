package dev.engine.fixture.plain;

import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpServer;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;

/** Framework-free HTTP application used by the JVM adapter end-to-end test. */
public final class FixtureApp {
    private FixtureApp() {}

    public static void main(String[] args) throws Exception {
        int port = Integer.parseInt(System.getenv().getOrDefault("PORT", "8080"));
        HttpServer server = HttpServer.create(new InetSocketAddress("127.0.0.1", port), 0);
        OrderController orders = new OrderController();
        server.createContext("/", exchange -> respond(exchange, 200, "jvm-plain"));
        server.createContext("/orders", exchange -> respond(exchange, 200, orders.handle("42")));
        server.createContext("/error", exchange -> {
            try {
                new OrderService().fail();
            } catch (RuntimeException expected) {
                // The test observes the failed method span.
            }
            respond(exchange, 500, "error");
        });
        server.createContext("/health", exchange -> respond(exchange, 200, "ok"));
        server.start();
    }

    private static void respond(HttpExchange exchange, int status, String body) throws IOException {
        byte[] bytes = body.getBytes(StandardCharsets.UTF_8);
        exchange.getResponseHeaders().add("content-type", "text/plain; charset=utf-8");
        exchange.sendResponseHeaders(status, bytes.length);
        exchange.getResponseBody().write(bytes);
        exchange.close();
    }
}
