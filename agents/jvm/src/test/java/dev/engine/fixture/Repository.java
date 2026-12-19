package dev.engine.fixture;

/** Synthetic repository so the method call chain has several frames. */
public final class Repository {
    public String find(String id) {
        return "order-" + id;
    }
}
