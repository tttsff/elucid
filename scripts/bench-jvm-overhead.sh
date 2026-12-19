#!/usr/bin/env bash
# Measure the JVM fixture startup and per-request cost with the pinned OTel
# agent, the Engine extension and reduced caps. Requires a built fixture jar,
# the prepared OTel agent and the built extension.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
JAVA="${ENGINE_JVM_JAVA:-${JAVA_HOME:-}/bin/java}"
if [ ! -x "$JAVA" ]; then JAVA="$(command -v java || true)"; fi
OTEL="$ROOT/agents/jvm/target/otel/opentelemetry-javaagent.jar"
EXTENSION="$ROOT/agents/jvm/target/engine-jvm-agent.jar"
JAR="$ROOT/fixtures/jvm-plain/target/jvm-plain-0.1.0.jar"
REQUESTS="${ENGINE_JVM_BENCH_REQUESTS:-50}"
if [ -z "$JAVA" ] || [ ! -f "$OTEL" ] || [ ! -f "$EXTENSION" ] || [ ! -f "$JAR" ]; then
  echo "missing benchmark prerequisite: java=$JAVA otel=$OTEL extension=$EXTENSION jar=$JAR" >&2
  exit 1
fi

measure() {
  local label="$1" port="$2" java_tool_options="$3"
  local log
  log="$(mktemp)"
  local started ended ready
  started="$(date +%s%N)"
  env -u JAVA_TOOL_OPTIONS PORT="$port" \
    OTEL_TRACES_EXPORTER=none OTEL_METRICS_EXPORTER=none OTEL_LOGS_EXPORTER=none \
    OTEL_SERVICE_NAME=jvm-overhead \
    ${java_tool_options:+JAVA_TOOL_OPTIONS="$java_tool_options"} \
    "$JAVA" -jar "$JAR" >"$log" 2>&1 &
  local pid=$!
  for _ in $(seq 1 1000); do
    if curl --silent --fail --max-time 1 "http://127.0.0.1:$port/health" >/dev/null; then
      ready=1
      break
    fi
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "fixture exited during startup ($label):" >&2
      cat "$log" >&2
      exit 1
    fi
    sleep 0.02
  done
  if [ "${ready:-0}" != "1" ]; then
    kill "$pid" 2>/dev/null || true
    echo "fixture did not become ready ($label):" >&2
    cat "$log" >&2
    exit 1
  fi
  ended="$(date +%s%N)"
  local startup_ms=$(( (ended - started) / 1000000 ))
  # Warm up once, then measure sequential requests.
  curl --silent --output /dev/null "http://127.0.0.1:$port/orders"
  local req_start req_end
  req_start="$(date +%s%N)"
  for _ in $(seq 1 "$REQUESTS"); do
    curl --silent --output /dev/null "http://127.0.0.1:$port/orders"
  done
  req_end="$(date +%s%N)"
  local per_request_us=$(( (req_end - req_start) / 1000 / REQUESTS ))
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  rm -f "$log"
  printf '%-28s startup_ms=%-5s orders_avg_us=%-6s\n' "$label" "$startup_ms" "$per_request_us"
}

BASE_PORT="${ENGINE_JVM_BENCH_PORT:-18180}"
measure "baseline" "$BASE_PORT" ""
measure "otel_agent" "$((BASE_PORT + 1))" \
  "-javaagent:$OTEL"
measure "otel_agent+extension" "$((BASE_PORT + 2))" \
  "-javaagent:$OTEL -Dotel.javaagent.extensions=$EXTENSION -Dengine.jvm.include=dev.engine.fixture.plain -Dengine.jvm.sourceRoot=$ROOT/fixtures/jvm-plain/src/main/java"
measure "extension+capped_depth" "$((BASE_PORT + 3))" \
  "-javaagent:$OTEL -Dotel.javaagent.extensions=$EXTENSION -Dengine.jvm.include=dev.engine.fixture.plain -Dengine.jvm.sourceRoot=$ROOT/fixtures/jvm-plain/src/main/java -Dengine.jvm.maxDepth=2 -Dengine.jvm.maxMethods=200"
