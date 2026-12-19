# web-spring fixture

Spring Boot 4.2.1 + React/Vite + H2/JDBC + an external HTTP call, used for the
M3 Spring/React onboarding acceptance.

- Java: `OrderController` → `OrderService` → `OrderRepository` (H2 SQL) and
  `ExternalClient` (`java.net.http.HttpClient` to `192.0.2.1`).
- React: `web/src/App.tsx` has a `Load orders` control whose handler
  `loadOrders` fetches `/api/orders`. The production build (with source maps and
  unminified handler names so the React mapping is demonstrable) is committed
  to `src/main/resources/static`.
- Readiness: `/actuator/health`; the `Load orders` control is the onboarding
  action.

Rebuild the frontend and the jar:

```sh
cd web
npm install
npm run build
cd ..
mvn -q -DskipTests package
```

Or let the JVM adapter's prepared plan run `mvn -q -DskipTests package`; the
committed static build is already present. The OTel Java agent and Engine JVM
extension are attached by the JVM adapter. Run the gated onboarding test with:

```sh
ENGINE_JVM_JAVA=/path/to/jdk21/bin/java \
ENGINE_JVM_MAVEN=/path/to/mvn \
cargo test -p engine --test spring_react_onboarding -- --nocapture
```
