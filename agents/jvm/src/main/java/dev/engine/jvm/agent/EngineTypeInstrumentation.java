package dev.engine.jvm.agent;

import dev.engine.jvm.advice.EngineJvmConfig;
import dev.engine.jvm.advice.EngineMethodAdvice;
import io.opentelemetry.javaagent.extension.instrumentation.TypeInstrumentation;
import io.opentelemetry.javaagent.extension.instrumentation.TypeTransformer;
import net.bytebuddy.description.method.MethodDescription;
import net.bytebuddy.description.type.TypeDescription;
import net.bytebuddy.matcher.ElementMatcher;
import net.bytebuddy.matcher.ElementMatchers;

/** Selects application classes and methods without touching JDK, library or agent internals. */
public final class EngineTypeInstrumentation implements TypeInstrumentation {
    @Override
    public ElementMatcher<TypeDescription> typeMatcher() {
        return ElementMatchers.not(ElementMatchers.isInterface())
            .and(ElementMatchers.not(ElementMatchers.isAnnotation()))
            .and(ElementMatchers.not(ElementMatchers.isEnum()))
            .and(ElementMatchers.not(ElementMatchers.isSynthetic()))
            .and(name -> EngineJvmConfig.get().isApplicationType(name.getName()));
    }

    @Override
    public void transform(TypeTransformer transformer) {
        transformer.applyAdviceToMethod(
            ElementMatchers.isMethod()
                .and(ElementMatchers.not(ElementMatchers.isConstructor()))
                .and(ElementMatchers.not(ElementMatchers.isTypeInitializer()))
                .and(ElementMatchers.not(ElementMatchers.isSynthetic()))
                .and(ElementMatchers.not(ElementMatchers.isBridge()))
                .and(ElementMatchers.not(ElementMatchers.isAbstract()))
                .and(ElementMatchers.not(ElementMatchers.isNative())),
            EngineMethodAdvice.class.getName());
    }
}
