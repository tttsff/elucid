package dev.engine.jvm.agent;

import dev.engine.jvm.advice.EngineJvmConfig;
import io.opentelemetry.javaagent.extension.AgentListener;
import io.opentelemetry.sdk.autoconfigure.AutoConfiguredOpenTelemetrySdk;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.time.Duration;

/** Announces the extension to the Engine session when the Engine supplied its endpoint. */
public final class EngineJvmHelloListener implements AgentListener {
    private static final HttpClient CLIENT = HttpClient.newBuilder()
        .connectTimeout(Duration.ofSeconds(2))
        .followRedirects(HttpClient.Redirect.NEVER)
        .build();

    @Override
    public void afterAgent(AutoConfiguredOpenTelemetrySdk configured) {
        try {
            Thread announcer = new Thread(
                () -> {
                    try {
                        announce();
                    } catch (Throwable ignored) {
                        // Agent install must never break the application.
                    }
                },
                "engine-jvm-hello"
            );
            announcer.setDaemon(true);
            announcer.start();
        } catch (Throwable ignored) {
            // Agent install must never break or delay the application.
        }
    }

    private static void announce() {
        String endpoint = System.getenv("ENGINE_AGENT_ENDPOINT");
        String token = System.getenv("ENGINE_AGENT_TOKEN");
        if (endpoint == null || endpoint.isBlank() || token == null || token.isBlank()) {
            return;
        }
        final URI uri;
        try {
            uri = URI.create(endpoint);
        } catch (IllegalArgumentException invalid) {
            System.err.println("engine-jvm: agent hello skipped: invalid endpoint");
            return;
        }
        if (!isLoopback(uri.getHost())) {
            System.err.println("engine-jvm: agent hello skipped: endpoint is not loopback");
            return;
        }
        String version = EngineJvmHelloListener.class.getPackage() == null
            ? EngineJvmConfig.AGENT_VERSION
            : EngineJvmHelloListener.class.getPackage().getImplementationVersion();
        if (version == null || version.isBlank()) {
            version = EngineJvmConfig.AGENT_VERSION;
        }
        String body = "{"
            + "\"agentId\":\"" + EngineJvmConfig.AGENT_ID + "\","
            + "\"agentVersion\":\"" + json(version) + "\","
            + "\"protocolVersion\":" + EngineJvmConfig.PROTOCOL_VERSION + ","
            + "\"pid\":" + ProcessHandle.current().pid() + ","
            + "\"attributes\":{\"vendor\":\"engine\",\"instrumentation\":\"methods\"}"
            + "}";
        try {
            HttpRequest request = HttpRequest.newBuilder(uri)
                .timeout(Duration.ofSeconds(2))
                .header("content-type", "application/json")
                .header("authorization", "Bearer " + token)
                .POST(HttpRequest.BodyPublishers.ofString(body))
                .build();
            HttpResponse<Void> response = CLIENT.send(request, HttpResponse.BodyHandlers.discarding());
            if (response.statusCode() < 200 || response.statusCode() >= 300) {
                System.err.println("engine-jvm: agent hello was rejected with HTTP " + response.statusCode());
            }
        } catch (Throwable error) {
            System.err.println("engine-jvm: agent hello failed: " + error.getClass().getSimpleName());
        }
    }

    private static boolean isLoopback(String host) {
        if (host == null) {
            return false;
        }
        String normalized = host.toLowerCase(java.util.Locale.ROOT);
        return normalized.equals("127.0.0.1")
            || normalized.equals("localhost")
            || normalized.equals("::1")
            || normalized.equals("[::1]");
    }

    private static String json(String value) {
        StringBuilder escaped = new StringBuilder(value.length() + 8);
        for (int index = 0; index < value.length(); index++) {
            char character = value.charAt(index);
            switch (character) {
                case '\\' -> escaped.append("\\\\");
                case '"' -> escaped.append("\\\"");
                case '\n' -> escaped.append("\\n");
                case '\r' -> escaped.append("\\r");
                case '\t' -> escaped.append("\\t");
                case '\b' -> escaped.append("\\b");
                case '\f' -> escaped.append("\\f");
                default -> {
                    if (character < 0x20) {
                        escaped.append(String.format("\\u%04x", (int) character));
                    } else {
                        escaped.append(character);
                    }
                }
            }
        }
        return escaped.toString();
    }
}
