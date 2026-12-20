package dev.engine.jvm.advice;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import java.lang.reflect.Method;
import org.junit.jupiter.api.Test;

final class EngineMethodInstrumentationTest {
    private static final class Sample {
        void instrumented() {}
    }

    @Test
    void failedSpanCreationRollsBackItsReservations() throws Exception {
        Method method = Sample.class.getDeclaredMethod("instrumented");
        long spansBefore = EngineMethodInstrumentation.spanReservationsForTest();
        int methodsBefore = EngineMethodInstrumentation.methodReservationsForTest();

        EngineMethodState state = EngineMethodInstrumentation.enterWithTracer(
            Sample.class,
            method,
            () -> {
                throw new IllegalStateException("tracer failed");
            }
        );

        assertNull(state);
        assertEquals(spansBefore, EngineMethodInstrumentation.spanReservationsForTest());
        assertEquals(methodsBefore, EngineMethodInstrumentation.methodReservationsForTest());
    }
}
