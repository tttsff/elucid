package dev.engine.jvm;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import dev.engine.jvm.StubServer.CollectedSpan;
import dev.engine.jvm.advice.EngineJvmConfig;
import java.nio.file.Path;
import io.opentelemetry.proto.trace.v1.Span;
import java.util.List;
import java.util.Map;
import java.util.function.Predicate;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.Timeout;

/** End-to-end tests for the Engine extension inside the pinned upstream Java agent. */
@Timeout(120)
final class EngineJvmAgentTest {
    @Test
    void method_spans_carry_source_frames_errors_and_suppress_upstream_duplicates() throws Exception {
        try (StubServer stub = new StubServer();
            AgentApp app = AgentApp.start(
                stub,
                Map.of(
                    "ENGINE_AGENT_ENDPOINT", stub.helloUrl(),
                    "ENGINE_AGENT_TOKEN", "test-token"
                ),
                List.of()
            )) {
            assertEquals(200, app.get("/method"), app.output());
            CollectedSpan method = await(stub, span -> span.span().getName().equals("OrderService.findOrder"), app);
            assertEquals("method", attribute(method.span(), "engine.span.kind"));
            assertEquals("jvm", attribute(method.span(), "engine.adapter.id"));
            assertEquals("dev.engine.fixture.OrderService", attribute(method.span(), "code.namespace"));
            assertEquals("findOrder", attribute(method.span(), "code.function"));
            String file = attribute(method.span(), "code.filepath");
            assertNotNull(file);
            assertTrue(file.endsWith("/dev/engine/fixture/OrderService.java"), file);
            assertNotNull(attribute(method.span(), "code.lineno"));
            String frames = attribute(method.span(), "engine.frames");
            assertNotNull(frames);
            assertTrue(frames.contains("OrderController.handle"), frames);

            List<String> hellos = awaitValue(stub::hellos, values -> !values.isEmpty());
            assertFalse(hellos.isEmpty());
            assertTrue(hellos.get(0).contains("\"agentId\":\"engine-jvm\""), hellos.get(0));
            assertTrue(hellos.get(0).contains("\"protocolVersion\":1"), hellos.get(0));
            assertEquals("Bearer test-token", awaitValue(stub::helloAuthorizations, values -> !values.isEmpty()).get(0));

            assertEquals(500, app.get("/error"), app.output());
            CollectedSpan failed = await(stub, span -> span.span().getName().equals("OrderService.fail"), app);
            assertEquals(
                io.opentelemetry.proto.trace.v1.Status.StatusCode.STATUS_CODE_ERROR,
                failed.span().getStatus().getCode()
            );
            assertTrue(failed.span().getEventsList().stream().anyMatch(event -> event.getName().equals("exception")));

            assertEquals(200, app.get("/sql"), app.output());
            await(stub, span -> span.scope().toLowerCase().contains("jdbc"), app);
            await(stub, span -> span.scope().toLowerCase().contains("http"), app);

            List<CollectedSpan> all = stub.spans();
            for (CollectedSpan span : all) {
                if (!"method".equals(attribute(span.span(), "engine.span.kind"))) {
                    continue;
                }
                String namespace = attribute(span.span(), "code.namespace");
                assertFalse(namespace.startsWith("java."), namespace);
                assertFalse(namespace.startsWith("jdk."), namespace);
                assertFalse(namespace.startsWith("com.sun."), namespace);
                assertFalse(namespace.startsWith("org.h2."), namespace);
                assertFalse(namespace.startsWith("dev.engine.jvm."), namespace);
            }
            assertEquals(
                1,
                all.stream()
                    .filter(span -> "method".equals(attribute(span.span(), "engine.span.kind")))
                    .filter(span -> span.span().getName().equals("OrderService.findOrder"))
                    .count()
            );
        }
    }

    @Test
    void method_depth_span_caps_are_bounded() throws Exception {
        try (StubServer stub = new StubServer();
            AgentApp app = AgentApp.start(stub, Map.of(), List.of("-Dengine.jvm.maxMethods=2"))) {
            assertEquals(200, app.get("/caps?mode=methods"), app.output());
            await(stub, span -> methodKind(span) && span.span().getName().startsWith("CapsService."), app);
            Thread.sleep(300);
            assertTrue(methodSpans(stub).size() <= 2, "maxMethods exceeded: " + methodSpans(stub).size());
        }
        try (StubServer stub = new StubServer();
            AgentApp app = AgentApp.start(stub, Map.of(), List.of("-Dengine.jvm.maxDepth=2"))) {
            assertEquals(200, app.get("/caps?mode=depth"), app.output());
            await(stub, span -> methodKind(span) && span.span().getName().equals("CapsService.recursive"), app);
            Thread.sleep(300);
            long recursion = methodSpans(stub).stream()
                .filter(span -> span.span().getName().equals("CapsService.recursive"))
                .count();
            assertTrue(recursion >= 1 && recursion <= 2, "recursion spans: " + recursion);
        }
        try (StubServer stub = new StubServer();
            AgentApp app = AgentApp.start(stub, Map.of(), List.of("-Dengine.jvm.maxSpans=3"))) {
            assertEquals(200, app.get("/caps?mode=methods"), app.output());
            await(stub, span -> methodKind(span), app);
            Thread.sleep(300);
            assertTrue(methodSpans(stub).size() <= 3, "maxSpans exceeded: " + methodSpans(stub).size());
        }
    }

    @Test
    void failing_exporter_and_absent_handshake_do_not_break_the_app() throws Exception {
        try (StubServer stub = new StubServer();
            AgentApp app = AgentApp.start(
                stub,
                Map.of(),
                List.of(),
                "http://127.0.0.1:9"
            )) {
            assertEquals(200, app.get("/health"), app.output());
            assertEquals(200, app.get("/method"), app.output());
            Thread.sleep(500);
            assertTrue(stub.hellos().isEmpty(), "hello must be a no-op without Engine env");
        }
    }

    @Test
    void help_does_not_escape_the_configured_source_root() {
        EngineJvmConfig config = EngineJvmConfig.get();
        String inside = config.sourcePath("dev.engine.fixture.OrderService", "OrderService.java");
        assertTrue(Path.of(inside).normalize().startsWith(config.sourceRoot()));
        String escaped = config.sourcePath(
            "dev.engine.fixture.OrderService",
            "../../../../etc/passwd"
        );
        assertTrue(escaped == null || !escaped.contains(".."), String.valueOf(escaped));
        if (escaped != null) {
            assertTrue(Path.of(escaped).normalize().startsWith(config.sourceRoot()));
        }
    }

    @Test
    void non_loopback_hello_endpoint_is_skipped_without_leaking_the_token() throws Exception {
        try (StubServer stub = new StubServer();
            AgentApp app = AgentApp.start(
                stub,
                Map.of(
                    "ENGINE_AGENT_ENDPOINT", "http://example.com/v1/agent/hello",
                    "ENGINE_AGENT_TOKEN", "test-token"
                ),
                List.of()
            )) {
            assertEquals(200, app.get("/health"), app.output());
            awaitOutput(app, "agent hello skipped: endpoint is not loopback");
            assertTrue(stub.hellos().isEmpty());
        }
    }

    @Test
    void rejected_handshake_is_reported_and_leaves_the_app_serving() throws Exception {
        try (StubServer stub = new StubServer()) {
            stub.setHelloStatus(426);
            try (AgentApp app = AgentApp.start(
                stub,
                Map.of(
                    "ENGINE_AGENT_ENDPOINT", stub.helloUrl(),
                    "ENGINE_AGENT_TOKEN", "test-token"
                ),
                List.of()
            )) {
                assertEquals(200, app.get("/health"), app.output());
                assertEquals(200, app.get("/method"), app.output());
                awaitValue(stub::hellos, values -> !values.isEmpty());
                awaitOutput(app, "agent hello was rejected with HTTP 426");
            }
        }
    }

    private static void awaitOutput(AgentApp app, String expected) throws Exception {
        long deadline = System.nanoTime() + 30_000_000_000L;
        while (System.nanoTime() < deadline) {
            if (app.output().contains(expected)) {
                return;
            }
            Thread.sleep(50);
        }
        assertTrue(app.output().contains(expected), "missing output: " + expected + "\n" + app.output());
    }

    private static boolean methodKind(CollectedSpan span) {
        return "method".equals(attribute(span.span(), "engine.span.kind"));
    }

    private static List<CollectedSpan> methodSpans(StubServer stub) {
        return stub.spans().stream().filter(EngineJvmAgentTest::methodKind).toList();
    }

    private static CollectedSpan await(
        StubServer stub,
        Predicate<CollectedSpan> predicate,
        AgentApp app
    ) throws Exception {
        long deadline = System.nanoTime() + 30_000_000_000L;
        while (System.nanoTime() < deadline) {
            for (CollectedSpan span : stub.spans()) {
                if (predicate.test(span)) {
                    return span;
                }
            }
            Thread.sleep(50);
        }
        throw new AssertionError("timed out waiting for span; app output:\n" + app.output());
    }

    private static <T> T awaitValue(java.util.function.Supplier<T> supplier, Predicate<T> predicate)
        throws Exception {
        long deadline = System.nanoTime() + 30_000_000_000L;
        while (System.nanoTime() < deadline) {
            T value = supplier.get();
            if (predicate.test(value)) {
                return value;
            }
            Thread.sleep(50);
        }
        throw new AssertionError("timed out waiting for stub value");
    }

    private static String attribute(Span span, String key) {
        return span.getAttributesList().stream()
            .filter(attribute -> attribute.getKey().equals(key))
            .map(attribute -> attribute.getValue().hasStringValue()
                ? attribute.getValue().getStringValue()
                : attribute.getValue().hasIntValue()
                    ? Long.toString(attribute.getValue().getIntValue())
                    : attribute.getValue().toString())
            .findFirst()
            .orElse(null);
    }
}
