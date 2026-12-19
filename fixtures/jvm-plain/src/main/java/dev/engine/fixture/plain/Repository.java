package dev.engine.fixture.plain;

/** Terminal method of the fixture's call chain. */
public final class Repository {
    public String find(String id) {
        return "order-" + id;
    }
}
