package dev.engine.jvm;

import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpServer;
import io.opentelemetry.proto.collector.trace.v1.ExportTraceServiceRequest;
import io.opentelemetry.proto.trace.v1.ResourceSpans;
import io.opentelemetry.proto.trace.v1.ScopeSpans;
import io.opentelemetry.proto.trace.v1.Span;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.Executors;

/** Local OTLP/hello stub. It accepts protobuf exports and records the hello handshake. */
final class StubServer implements AutoCloseable {
    record CollectedSpan(String scope, Span span) {}

    private final HttpServer server;
    private final List<CollectedSpan> spans = Collections.synchronizedList(new ArrayList<>());
    private final List<String> hellos = Collections.synchronizedList(new ArrayList<>());
    private final List<String> helloAuthorizations = Collections.synchronizedList(new ArrayList<>());
    private final List<String> parseErrors = Collections.synchronizedList(new ArrayList<>());
    private volatile int helloStatus = 200;

    StubServer() throws IOException {
        server = HttpServer.create(new InetSocketAddress("127.0.0.1", 0), 0);
        server.setExecutor(Executors.newCachedThreadPool());
        server.createContext("/v1/traces", this::traces);
        server.createContext("/v1/agent/hello", this::hello);
        server.start();
    }

    private void traces(HttpExchange exchange) throws IOException {
        try {
            byte[] body = exchange.getRequestBody().readAllBytes();
            if (body.length > 0) {
                ExportTraceServiceRequest request = ExportTraceServiceRequest.parseFrom(body);
                for (ResourceSpans resource : request.getResourceSpansList()) {
                    for (ScopeSpans scope : resource.getScopeSpansList()) {
                        String name = scope.getScope().getName();
                        for (Span span : scope.getSpansList()) {
                            spans.add(new CollectedSpan(name, span));
                        }
                    }
                }
            }
            exchange.sendResponseHeaders(200, -1);
        } catch (Exception error) {
            parseErrors.add(error.toString());
            exchange.sendResponseHeaders(400, -1);
        } finally {
            exchange.close();
        }
    }

    private void hello(HttpExchange exchange) throws IOException {
        try {
            byte[] body = exchange.getRequestBody().readAllBytes();
            hellos.add(new String(body, StandardCharsets.UTF_8));
            String authorization = exchange.getRequestHeaders().getFirst("authorization");
            helloAuthorizations.add(authorization == null ? "" : authorization);
            exchange.sendResponseHeaders(helloStatus, -1);
        } finally {
            exchange.close();
        }
    }

    void setHelloStatus(int status) {
        this.helloStatus = status;
    }

    String endpoint() {
        return "http://127.0.0.1:" + server.getAddress().getPort();
    }

    String helloUrl() {
        return endpoint() + "/v1/agent/hello";
    }

    List<CollectedSpan> spans() {
        synchronized (spans) {
            return new ArrayList<>(spans);
        }
    }

    List<String> hellos() {
        synchronized (hellos) {
            return new ArrayList<>(hellos);
        }
    }

    List<String> helloAuthorizations() {
        synchronized (helloAuthorizations) {
            return new ArrayList<>(helloAuthorizations);
        }
    }

    List<String> parseErrors() {
        synchronized (parseErrors) {
            return new ArrayList<>(parseErrors);
        }
    }

    @Override
    public void close() {
        server.stop(0);
    }
}
