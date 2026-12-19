package dev.engine.fixture;

/** Methods used by the method/depth/span cap tests. */
public final class CapsService {
    public int one() {
        return 1;
    }

    public int two() {
        return 2;
    }

    public int three() {
        return 3;
    }

    public int recursive(int value) {
        return value <= 0 ? 0 : recursive(value - 1) + 1;
    }
}
