package dev.engine.jvm.agent;

import io.opentelemetry.javaagent.extension.instrumentation.InstrumentationModule;
import io.opentelemetry.javaagent.extension.instrumentation.TypeInstrumentation;
import io.opentelemetry.sdk.autoconfigure.spi.ConfigProperties;
import java.util.List;
import net.bytebuddy.matcher.ElementMatchers;

/** Registers Engine's application-method span instrumentation. */
public final class EngineJvmInstrumentationModule extends InstrumentationModule {
    public EngineJvmInstrumentationModule() {
        super("engine-jvm", "engine-methods");
    }

    @Override
    public boolean defaultEnabled(ConfigProperties config) {
        return config.getBoolean("engine.jvm.enabled", true);
    }

    @Override
    public List<TypeInstrumentation> typeInstrumentations() {
        return List.of(new EngineTypeInstrumentation());
    }

    @Override
    public boolean isHelperClass(String className) {
        return className.startsWith("dev.engine.jvm.advice.");
    }

    @Override
    public List<String> getAdditionalHelperClassNames() {
        return List.of(
            "dev.engine.jvm.advice.EngineJvmConfig",
            "dev.engine.jvm.advice.EngineMethodInstrumentation",
            "dev.engine.jvm.advice.EngineMethodState"
        );
    }

    @Override
    public net.bytebuddy.matcher.ElementMatcher.Junction<ClassLoader> classLoaderMatcher() {
        return ElementMatchers.any();
    }

    @Override
    public int order() {
        return 100;
    }
}
