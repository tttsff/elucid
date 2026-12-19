package dev.engine.jvm;

import java.io.BufferedReader;
import java.io.File;
import java.io.InputStreamReader;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicReference;
import org.junit.jupiter.api.Assumptions;

/** Launches the framework-free fixture with the pinned OTel agent and Engine extension. */
final class AgentApp implements AutoCloseable {
    private final Process process;
    private final int port;
    private final StringBuilder output;
    private final HttpClient client = HttpClient.newBuilder().connectTimeout(Duration.ofSeconds(2)).build();

    private AgentApp(Process process, int port, StringBuilder output) {
        this.process = process;
        this.port = port;
        this.output = output;
    }

    static AgentApp start(StubServer stub, Map<String, String> extraEnv, List<String> extraJvmOptions)
        throws Exception {
        return start(stub, extraEnv, extraJvmOptions, null);
    }

    static AgentApp start(
        StubServer stub,
        Map<String, String> extraEnv,
        List<String> extraJvmOptions,
        String otlpEndpoint
    ) throws Exception {
        String otelAgent = System.getProperty("engine.jvm.otelAgent");
        String extension = System.getProperty("engine.jvm.agentJar");
        String sourceRoot = System.getProperty("engine.jvm.fixtureSourceRoot");
        Assumptions.assumeTrue(
            otelAgent != null && Files.isRegularFile(Path.of(otelAgent)),
            "run scripts/prepare-jvm-agent.sh to enable the JVM agent tests"
        );
        Assumptions.assumeTrue(
            extension != null && Files.isRegularFile(Path.of(extension)),
            "build the extension test jar with: ./mvnw process-test-classes"
        );
        List<String> command = new ArrayList<>();
        command.add(Path.of(System.getProperty("java.home"), "bin", "java").toString());
        command.add("-javaagent:" + otelAgent);
        command.add("-Dotel.javaagent.extensions=" + extension);
        command.add("-Dotel.service.name=engine-jvm-test");
        command.add("-Dotel.exporter.otlp.endpoint=" + (otlpEndpoint == null ? stub.endpoint() : otlpEndpoint));
        command.add("-Dotel.exporter.otlp.protocol=http/protobuf");
        command.add("-Dotel.traces.exporter=otlp");
        command.add("-Dotel.metrics.exporter=none");
        command.add("-Dotel.logs.exporter=none");
        command.add("-Dotel.traces.sampler=always_on");
        command.add("-Dotel.bsp.schedule.delay=50");
        command.add("-Dotel.bsp.max.export.batch.size=1");
        command.add("-Dengine.jvm.include=dev.engine.fixture");
        command.add("-Dengine.jvm.sourceRoot=" + sourceRoot);
        command.addAll(extraJvmOptions);
        command.add("-cp");
        command.add(childClasspath());
        command.add("dev.engine.fixture.FixtureApp");

        ProcessBuilder builder = new ProcessBuilder(command).redirectErrorStream(true);
        Map<String, String> environment = builder.environment();
        environment.put("OTEL_EXPORTER_OTLP_ENDPOINT", otlpEndpoint == null ? stub.endpoint() : otlpEndpoint);
        environment.put("OTEL_EXPORTER_OTLP_PROTOCOL", "http/protobuf");
        environment.put("OTEL_TRACES_EXPORTER", "otlp");
        environment.put("OTEL_METRICS_EXPORTER", "none");
        environment.put("OTEL_LOGS_EXPORTER", "none");
        environment.put("OTEL_TRACES_SAMPLER", "always_on");
        environment.put("OTEL_SERVICE_NAME", "engine-jvm-test");
        environment.remove("ENGINE_AGENT_ENDPOINT");
        environment.remove("ENGINE_AGENT_TOKEN");
        environment.putAll(extraEnv);
        Process process = builder.start();
        StringBuilder output = new StringBuilder();
        AtomicReference<String> ready = new AtomicReference<>();
        Thread reader = new Thread(() -> {
            try (BufferedReader lines = new BufferedReader(
                    new InputStreamReader(process.getInputStream(), StandardCharsets.UTF_8))) {
                String line;
                while ((line = lines.readLine()) != null) {
                    synchronized (output) {
                        output.append(line).append('\n');
                    }
                    if (line.startsWith("READY ")) {
                        ready.set(line.substring("READY ".length()).trim());
                    }
                }
            } catch (Exception ignored) {
                // The process closed its output.
            }
        }, "engine-jvm-fixture-reader");
        reader.setDaemon(true);
        reader.start();
        long deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(40);
        while (ready.get() == null && System.nanoTime() < deadline) {
            if (!process.isAlive()) {
                String captured;
                synchronized (output) {
                    captured = output.toString();
                }
                throw new AssertionError("JVM fixture exited before READY:\n" + captured);
            }
            Thread.sleep(50);
        }
        if (ready.get() == null) {
            process.destroyForcibly();
            String captured;
            synchronized (output) {
                captured = output.toString();
            }
            throw new AssertionError("JVM fixture did not print READY:\n" + captured);
        }
        return new AgentApp(process, Integer.parseInt(ready.get()), output);
    }

    private static String childClasspath() {
        List<String> entries = new ArrayList<>();
        try {
            entries.add(Path.of(AgentApp.class.getProtectionDomain().getCodeSource().getLocation().toURI()).toString());
        } catch (Exception error) {
            throw new IllegalStateException("could not locate test classes", error);
        }
        for (String entry : System.getProperty("java.class.path", "").split(File.pathSeparator)) {
            String name = Path.of(entry).getFileName() == null
                ? ""
                : Path.of(entry).getFileName().toString();
            if (name.startsWith("h2-") && name.endsWith(".jar")) {
                entries.add(entry);
            }
        }
        return String.join(File.pathSeparator, entries);
    }

    int get(String path) throws Exception {
        HttpRequest request = HttpRequest.newBuilder(URI.create("http://127.0.0.1:" + port + path))
            .timeout(Duration.ofSeconds(10))
            .GET()
            .build();
        return client.send(request, HttpResponse.BodyHandlers.discarding()).statusCode();
    }

    String output() {
        synchronized (output) {
            return output.toString();
        }
    }

    @Override
    public void close() {
        process.destroy();
        try {
            if (!process.waitFor(5, TimeUnit.SECONDS)) {
                process.destroyForcibly();
            }
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
            process.destroyForcibly();
        }
    }
}
