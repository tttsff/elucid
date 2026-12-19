package dev.engine.jvm.advice;

import io.opentelemetry.api.trace.Span;
import io.opentelemetry.context.Scope;

/** Per-invocation state passed from method-enter advice to method-exit advice. */
public final class EngineMethodState {
    private final Span span;
    private final Scope scope;

    EngineMethodState(Span span, Scope scope) {
        this.span = span;
        this.scope = scope;
    }

    public Span span() {
        return span;
    }

    public Scope scope() {
        return scope;
    }
}
