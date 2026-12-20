package dev.engine.jvm.advice;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

final class EngineJvmConfigTest {
    @Test
    void prefixMatchingRespectsClassAndPackageBoundaries() {
        assertTrue(EngineJvmConfig.matches("com.example.app.Controller", "com.example.app"));
        assertTrue(
            EngineJvmConfig.matches(
                "com.example.app.Controller$Inner",
                "com.example.app.Controller"
            )
        );
        assertTrue(EngineJvmConfig.matches("com.example.app.Controller", "com.example.app."));
        assertTrue(EngineJvmConfig.matches("com.example.app.Controller", "com.example.app.Controller"));
        assertFalse(EngineJvmConfig.matches("com.example.application.Controller", "com.example.app"));
        assertFalse(EngineJvmConfig.matches("com.example.applet.Controller", "com.example.app"));
        assertFalse(
            EngineJvmConfig.matches(
                "com.example.app.ControllerFactory",
                "com.example.app.Controller"
            )
        );
        assertFalse(EngineJvmConfig.matches("com.example.app.Controller", ""));
        assertFalse(EngineJvmConfig.matches(null, "com.example.app"));
        assertFalse(EngineJvmConfig.matches("com.example.app.Controller", null));
    }
}
