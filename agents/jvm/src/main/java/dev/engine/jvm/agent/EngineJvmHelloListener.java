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
    @Override
    public void afterAgent(AutoConfiguredOpenTelemetrySdk configured) {
        try {
            announce();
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
            HttpClient client = HttpClient.newBuilder()
                .connectTimeout(Duration.ofSeconds(2))
                .build();
            HttpRequest request = HttpRequest.newBuilder(URI.create(endpoint))
                .timeout(Duration.ofSeconds(2))
                .header("content-type", "application/json")
                .header("authorization", "Bearer " + token)
                .POST(HttpRequest.BodyPublishers.ofString(body))
                .build();
            HttpResponse<Void> response = client.send(request, HttpResponse.BodyHandlers.discarding());
            if (response.statusCode() < 200 || response.statusCode() >= 300) {
                System.err.println("engine-jvm: agent hello was rejected with HTTP " + response.statusCode());
            }
        } catch (Throwable error) {
            System.err.println("engine-jvm: agent hello failed: " + error.getClass().getSimpleName());
        }
    }

    private static String json(String value) {
        return value.replace("\\", "\\\\").replace("\"", "\\\"");
    }
}
