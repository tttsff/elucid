package dev.engine.fixture.plain;

/** Application service with normal and failing methods. */
public final class OrderService {
    private final Repository repository = new Repository();

    public String findOrder(String id) {
        return repository.find(id);
    }

    public void fail() {
        throw new IllegalStateException("jvm-plain fixture failure");
    }
}
