package dev.engine.jvm.advice;

import java.lang.reflect.Method;
import net.bytebuddy.asm.Advice;

/** Inline advice that creates a bounded span for each application method invocation. */
public final class EngineMethodAdvice {
    @Advice.OnMethodEnter(suppress = Throwable.class)
    public static EngineMethodState enter(
        @Advice.Origin Class<?> type,
        @Advice.Origin Method method
    ) {
        return EngineMethodInstrumentation.enter(type, method);
    }

    @Advice.OnMethodExit(onThrowable = Throwable.class, suppress = Throwable.class)
    public static void exit(
        @Advice.Enter EngineMethodState state,
        @Advice.Thrown Throwable thrown
    ) {
        EngineMethodInstrumentation.exit(state, thrown);
    }
}
