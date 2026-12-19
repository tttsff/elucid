# Engine JVM agent extension

An OpenTelemetry Java agent extension loaded by the pinned upstream Java agent.
It adds bounded application-method spans, source/frame attributes, exception
status and an Engine session handshake. It does not export telemetry itself;
the upstream agent's OTLP exporter does that.

## Build and test

Requirements: JDK 21 and the included Maven wrapper.

```sh
scripts/prepare-jvm-agent.sh
cd agents/jvm
./mvnw package
```

The extension artifact is `target/engine-jvm-agent.jar`; `./mvnw test` uses
`target/engine-jvm-agent-test.jar`, which is built before the tests. The tests
skip cleanly when the prepared upstream agent is absent. The upstream agent is
downloaded by the prepare script to `target/otel/opentelemetry-javaagent.jar`
with a pinned SHA-256. It is not downloaded at application runtime.

To attach both to an application:

```sh
java \
  -javaagent:agents/jvm/target/otel/opentelemetry-javaagent.jar \
  -Dotel.javaagent.extensions=agents/jvm/target/engine-jvm-agent.jar \
  -Dotel.service.name=orders \
  -Dotel.exporter.otlp.endpoint=http://127.0.0.1:43124 \
  -Dotel.exporter.otlp.protocol=http/protobuf \
  -Dotel.traces.exporter=otlp \
  -Dotel.metrics.exporter=none \
  -Dotel.logs.exporter=none \
  -Dengine.jvm.include=com.example.orders \
  -Dengine.jvm.sourceRoot=/repo/src/main/java \
  -jar target/orders.jar
```

| Property | Environment fallback | Default | Purpose |
| --- | --- | --- | --- |
| `engine.jvm.include` | `ENGINE_JVM_INCLUDE` | all non-library classes | Comma-separated package prefixes to instrument. |
| `engine.jvm.exclude` | `ENGINE_JVM_EXCLUDE` | JDK/library/agent internals | Comma-separated package prefixes to skip. |
| `engine.jvm.sourceRoot` | `ENGINE_JVM_SOURCE_ROOT` | `$PWD/src/main/java` | Source root used for `code.filepath` and `engine.frames`. |
| `engine.jvm.maxMethods` | `ENGINE_JVM_MAX_METHODS` | 500 | Maximum distinct application methods that get spans. |
| `engine.jvm.maxDepth` | `ENGINE_JVM_MAX_DEPTH` | 16 | Maximum nested method spans per thread. |
| `engine.jvm.maxSpans` | `ENGINE_JVM_MAX_SPANS` | 50000 | Maximum method spans per process lifetime. |
| `engine.jvm.maxFrames` | `ENGINE_JVM_MAX_FRAMES` | 16 | Maximum caller frames in `engine.frames`. |
| `engine.jvm.enabled` | n/a | true | Temporary module enable switch. |

When `ENGINE_AGENT_ENDPOINT` and `ENGINE_AGENT_TOKEN` are set, the extension
posts `{"agentId":"engine-jvm","agentVersion":..., "protocolVersion":1, ...}`
to that endpoint with a bearer token. Absent or failing handshakes are no-ops
and never affect the application.

The extension skips constructors, abstract/native/synthetic methods, JDK and
framework/library classes, its own classes and the upstream agent's classes.
Its advice swallows all of its own failures.
