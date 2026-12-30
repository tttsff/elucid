// The function clang's `@available` checks call when the version is not known
// at compile time. macOS ships it in compiler-rt, which Rust's `-nodefaultlibs`
// link line leaves out. C's `__isPlatformVersionAtLeast` becomes the Mach-O
// symbol `___isPlatformVersionAtLeast` that ONNX Runtime asks for.
#if defined(__APPLE__)
#include <stdint.h>
#include <sys/sysctl.h>

static int32_t next_component(const char **cursor) {
    const char *at = *cursor;
    while (*at != '\0' && (*at < '0' || *at > '9')) {
        at++;
    }
    int32_t value = 0;
    while (*at >= '0' && *at <= '9') {
        value = value * 10 + (*at - '0');
        at++;
    }
    *cursor = at;
    return value;
}

int32_t __isPlatformVersionAtLeast(uint32_t platform, uint32_t major, uint32_t minor, uint32_t subminor) {
    // 1 is macOS. Other platforms are never the target of this app.
    if (platform != 1) {
        return 0;
    }
    char version[64];
    size_t size = sizeof(version);
    if (sysctlbyname("kern.osproductversion", version, &size, NULL, 0) != 0 || size == 0) {
        // Unknown version: assume a current Mac rather than turning features off.
        return 1;
    }
    version[size < sizeof(version) ? size : sizeof(version) - 1] = '\0';
    const char *at = version;
    int32_t current_major = next_component(&at);
    int32_t current_minor = next_component(&at);
    int32_t current_patch = next_component(&at);
    if (current_major != (int32_t)major) {
        return current_major > (int32_t)major;
    }
    if (current_minor != (int32_t)minor) {
        return current_minor > (int32_t)minor;
    }
    return current_patch >= (int32_t)subminor;
}
#endif
