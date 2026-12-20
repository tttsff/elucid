package dev.engine.jvm.advice;

import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** Runtime configuration shared by the instrumentation and its advice. */
public final class EngineJvmConfig {
    public static final String AGENT_ID = "engine-jvm";
    public static final String AGENT_VERSION = "0.1.0";
    public static final int PROTOCOL_VERSION = 1;
    public static final String ADAPTER_ID = "jvm";

    private static final String[] BUILTIN_EXCLUDES = {
        "java.",
        "javax.",
        "jdk.",
        "sun.",
        "com.sun.",
        "org.w3c.",
        "org.xml.",
        "io.opentelemetry.",
        "net.bytebuddy.",
        "dev.engine.jvm.",
        "org.junit.",
        "org.gradle.",
        "kotlin.",
        "scala.",
        "groovy.",
        "org.slf4j.",
        "ch.qos.logback.",
        "org.springframework.",
        "org.hibernate.",
        "org.apache.",
        "com.zaxxer.",
        "com.fasterxml.",
        "org.eclipse.",
        "javax.servlet.",
        "jakarta.servlet.",
        "org.postgresql.",
        "com.mysql.",
        "org.sqlite.",
        "org.h2.",
        "okhttp3.",
        "reactor.",
        "io.netty.",
        "io.undertow.",
        "org.tomcat.",
        "com.mchange.",
    };

    private static final EngineJvmConfig INSTANCE = new EngineJvmConfig();

    private final List<String> include;
    private final List<String> exclude;
    private final Path sourceRoot;
    private final int maxMethods;
    private final int maxDepth;
    private final int maxSpans;
    private final int maxFrames;

    private EngineJvmConfig() {
        this.include = prefixes(read("engine.jvm.include", "ENGINE_JVM_INCLUDE"));
        this.exclude = prefixes(read("engine.jvm.exclude", "ENGINE_JVM_EXCLUDE"));
        String configuredRoot = read("engine.jvm.sourceRoot", "ENGINE_JVM_SOURCE_ROOT");
        Path root;
        if (configuredRoot == null || configuredRoot.isBlank()) {
            root = Paths.get(System.getProperty("user.dir", "."), "src", "main", "java");
        } else {
            root = Paths.get(configuredRoot);
        }
        this.sourceRoot = root.toAbsolutePath().normalize();
        this.maxMethods = positive(read("engine.jvm.maxMethods", "ENGINE_JVM_MAX_METHODS"), 500);
        this.maxDepth = positive(read("engine.jvm.maxDepth", "ENGINE_JVM_MAX_DEPTH"), 16);
        this.maxSpans = positive(read("engine.jvm.maxSpans", "ENGINE_JVM_MAX_SPANS"), 50000);
        this.maxFrames = positive(read("engine.jvm.maxFrames", "ENGINE_JVM_MAX_FRAMES"), 16);
    }

    public static EngineJvmConfig get() {
        return INSTANCE;
    }

    private static String read(String property, String environment) {
        String value = System.getProperty(property);
        if (value == null || value.isBlank()) {
            value = System.getenv(environment);
        }
        return value;
    }

    private static List<String> prefixes(String value) {
        if (value == null || value.isBlank()) {
            return List.of();
        }
        List<String> result = new ArrayList<>();
        for (String item : Arrays.asList(value.split(","))) {
            String trimmed = item.trim();
            if (!trimmed.isEmpty()) {
                result.add(trimmed);
            }
        }
        return result;
    }

    private static int positive(String value, int fallback) {
        if (value == null || value.isBlank()) {
            return fallback;
        }
        try {
            return Math.max(1, Integer.parseInt(value.trim()));
        } catch (NumberFormatException ignored) {
            return fallback;
        }
    }

    public List<String> include() {
        return include;
    }

    public List<String> exclude() {
        return exclude;
    }

    public Path sourceRoot() {
        return sourceRoot;
    }

    public int maxMethods() {
        return maxMethods;
    }

    public int maxDepth() {
        return maxDepth;
    }

    public int maxSpans() {
        return maxSpans;
    }

    public int maxFrames() {
        return maxFrames;
    }

    public boolean isApplicationType(String className) {
        if (className == null || className.isEmpty()) {
            return false;
        }
        if (!include.isEmpty() && include.stream().noneMatch(prefix -> matches(className, prefix))) {
            return false;
        }
        if (exclude.stream().anyMatch(prefix -> matches(className, prefix))) {
            return false;
        }
        return Arrays.stream(BUILTIN_EXCLUDES).noneMatch(prefix -> matches(className, prefix));
    }

    public boolean isApplicationFrame(String className) {
        return isApplicationType(className)
            && !className.startsWith("java.")
            && !className.startsWith("javax.")
            && !className.startsWith("jdk.")
            && !className.startsWith("sun.")
            && !className.startsWith("com.sun.");
    }

    static boolean matches(String className, String prefix) {
        if (className == null || prefix == null || prefix.isEmpty()) {
            return false;
        }
        if (prefix.endsWith(".")) {
            return className.startsWith(prefix);
        }
        return className.equals(prefix)
            || className.startsWith(prefix + ".")
            || className.startsWith(prefix + "$");
    }

    /** Resolve the source path for a class frame using the configured source root. */
    public String sourcePath(String className, String fileName) {
        if (className == null || className.isEmpty()) {
            return null;
        }
        String simpleName = className;
        int separator = className.lastIndexOf('.');
        String packageName = separator > 0 ? className.substring(0, separator) : "";
        if (simpleName.indexOf('$') > 0) {
            simpleName = simpleName.substring(0, simpleName.indexOf('$'));
        } else if (separator > 0) {
            simpleName = simpleName.substring(separator + 1);
        }
        String sourceFile = fileName;
        if (sourceFile == null
            || sourceFile.isBlank()
            || sourceFile.contains("/")
            || sourceFile.contains("\\")
            || sourceFile.contains("..")
            || Paths.get(sourceFile).isAbsolute()) {
            sourceFile = simpleName + ".java";
        }
        Path packagePath = packageName.isEmpty()
            ? Paths.get("")
            : Paths.get(packageName.replace('.', '/'));
        Path resolved = sourceRoot.resolve(packagePath).resolve(sourceFile).normalize();
        if (!resolved.startsWith(sourceRoot)) {
            return null;
        }
        return resolved.toString();
    }
}
