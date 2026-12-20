package dev.engine.jvm.advice;

import io.opentelemetry.api.GlobalOpenTelemetry;
import io.opentelemetry.api.trace.Span;
import io.opentelemetry.api.trace.StatusCode;
import io.opentelemetry.api.trace.Tracer;
import io.opentelemetry.context.Scope;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.Supplier;

/** Bounded application-method span creation. Every failure is swallowed. */
public final class EngineMethodInstrumentation {
    private static final EngineJvmConfig CONFIG = EngineJvmConfig.get();
    private static final Set<String> METHODS = ConcurrentHashMap.newKeySet();
    private static final AtomicInteger METHOD_COUNT = new AtomicInteger();
    private static final AtomicLong SPANS = new AtomicLong();
    private static final ThreadLocal<Integer> DEPTH = ThreadLocal.withInitial(() -> 0);

    private EngineMethodInstrumentation() {}

    private static Tracer tracer() {
        return GlobalOpenTelemetry.getTracer(
            EngineJvmConfig.AGENT_ID,
            EngineJvmConfig.AGENT_VERSION
        );
    }

    public static EngineMethodState enter(Class<?> type, Method method) {
        return enterWithTracer(type, method, EngineMethodInstrumentation::tracer);
    }

    static EngineMethodState enterWithTracer(
        Class<?> type,
        Method method,
        Supplier<Tracer> tracerSupplier
    ) {
        boolean methodReserved = false;
        boolean spanReserved = false;
        boolean depthReserved = false;
        String key = null;
        Span span = null;
        Scope scope = null;
        try {
            if (type == null || method == null) {
                return null;
            }
            int depth = DEPTH.get();
            if (depth >= CONFIG.maxDepth()) {
                return null;
            }
            key = type.getName() + "#" + method.getName();
            if (METHODS.add(key)) {
                methodReserved = true;
                if (METHOD_COUNT.incrementAndGet() > CONFIG.maxMethods()) {
                    METHODS.remove(key);
                    METHOD_COUNT.decrementAndGet();
                    methodReserved = false;
                    return null;
                }
            }
            long spans = SPANS.incrementAndGet();
            if (spans > CONFIG.maxSpans()) {
                SPANS.decrementAndGet();
                return null;
            }
            spanReserved = true;
            span = tracerSupplier.get().spanBuilder(spanName(type, method)).startSpan();
            StackTraceElement[] stack = new Throwable().getStackTrace();
            int methodFrame = findMethodFrame(stack, type.getName(), method.getName());
            applyAttributes(span, type, method, stack, methodFrame);
            scope = span.makeCurrent();
            DEPTH.set(depth + 1);
            depthReserved = true;
            return new EngineMethodState(span, scope);
        } catch (Throwable ignored) {
            if (depthReserved) {
                int depth = Math.max(0, DEPTH.get() - 1);
                DEPTH.set(depth);
            }
            if (scope != null) {
                try {
                    scope.close();
                } catch (Throwable ignoredScope) {
                    // Instrumentation cleanup must never affect application behavior.
                }
            }
            if (span != null) {
                try {
                    span.end();
                } catch (Throwable ignoredSpan) {
                    // Instrumentation cleanup must never affect application behavior.
                }
            }
            if (spanReserved) {
                SPANS.decrementAndGet();
            }
            if (methodReserved && key != null) {
                METHODS.remove(key);
                METHOD_COUNT.decrementAndGet();
            }
            return null;
        }
    }

    static long spanReservationsForTest() {
        return SPANS.get();
    }

    static int methodReservationsForTest() {
        return METHOD_COUNT.get();
    }

    public static void exit(EngineMethodState state, Throwable thrown) {
        if (state == null) {
            return;
        }
        try {
            if (thrown != null) {
                state.span().recordException(thrown);
                String message = thrown.getMessage() == null
                    ? thrown.getClass().getName()
                    : thrown.getMessage();
                state.span().setStatus(StatusCode.ERROR, message);
            } else {
                state.span().setStatus(StatusCode.OK);
            }
        } catch (Throwable ignored) {
            // Span completion must not affect application behavior.
        } finally {
            try {
                state.scope().close();
            } catch (Throwable ignored) {
                // Ignore scope failures.
            }
            try {
                state.span().end();
            } catch (Throwable ignored) {
                // Ignore end failures.
            }
            try {
                int depth = Math.max(0, DEPTH.get() - 1);
                DEPTH.set(depth);
            } catch (Throwable ignored) {
                // Ignore depth bookkeeping failures.
            }
        }
    }

    private static String spanName(Class<?> type, Method method) {
        String simple = type.getSimpleName();
        if (simple == null || simple.isEmpty()) {
            simple = type.getName();
        }
        return simple + "." + method.getName();
    }

    private static int findMethodFrame(StackTraceElement[] stack, String className, String methodName) {
        for (int index = 0; index < stack.length; index++) {
            StackTraceElement frame = stack[index];
            if (className.equals(frame.getClassName()) && methodName.equals(frame.getMethodName())) {
                return index;
            }
        }
        return -1;
    }

    private static void applyAttributes(
        Span span,
        Class<?> type,
        Method method,
        StackTraceElement[] stack,
        int methodFrame
    ) {
        span.setAttribute("engine.span.kind", "method");
        span.setAttribute("engine.adapter.id", EngineJvmConfig.ADAPTER_ID);
        span.setAttribute("engine.adapter.version", EngineJvmConfig.AGENT_VERSION);
        span.setAttribute("code.namespace", type.getName());
        span.setAttribute("code.function", method.getName());
        if (methodFrame >= 0) {
            StackTraceElement frame = stack[methodFrame];
            String file = CONFIG.sourcePath(type.getName(), frame.getFileName());
            if (file != null) {
                span.setAttribute("code.filepath", file);
            }
            if (frame.getLineNumber() > 0) {
                span.setAttribute("code.lineno", (long) frame.getLineNumber());
            }
        } else {
            String file = CONFIG.sourcePath(type.getName(), null);
            if (file != null) {
                span.setAttribute("code.filepath", file);
            }
        }
        String frames = framesJson(stack, methodFrame);
        if (frames != null) {
            span.setAttribute("engine.frames", frames);
        }
    }

    private static String framesJson(StackTraceElement[] stack, int methodFrame) {
        if (methodFrame < 0) {
            return null;
        }
        List<String> frames = new ArrayList<>();
        int start = methodFrame + 1;
        for (int index = start; index < stack.length && frames.size() < CONFIG.maxFrames(); index++) {
            StackTraceElement frame = stack[index];
            String className = frame.getClassName();
            if (className == null || className.startsWith("dev.engine.jvm.")) {
                continue;
            }
            boolean application = CONFIG.isApplicationFrame(className);
            String file = application
                ? CONFIG.sourcePath(className, frame.getFileName())
                : frame.getFileName();
            if (file == null || file.isBlank()) {
                continue;
            }
            frames.add("{"
                + "\"file\":\"" + json(file) + "\","
                + "\"function\":\"" + json(className + "." + frame.getMethodName()) + "\","
                + "\"line\":" + Math.max(1, frame.getLineNumber()) + ","
                + "\"module\":\"" + json(className) + "\","
                + "\"isApplication\":" + (application ? "true" : "false")
                + "}");
        }
        if (frames.isEmpty()) {
            return null;
        }
        return "[" + String.join(",", frames) + "]";
    }

    private static String json(String value) {
        if (value == null) {
            return "";
        }
        return value.replace("\\", "\\\\").replace("\"", "\\\"");
    }
}
