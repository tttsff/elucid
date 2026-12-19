package dev.engine.fixture;

/** Synthetic service with normal and failing application methods. */
public final class OrderService {
    private final Repository repository = new Repository();

    public String findOrder(String id) {
        return repository.find(id);
    }

    public void fail() {
        throw new IllegalStateException("fixture failure");
    }
}
