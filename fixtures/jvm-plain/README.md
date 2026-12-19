# jvm-plain fixture

A framework-free Java 17 HTTP application built as a runnable shaded jar. It is
used by the JVM adapter and Engine end-to-end tests: `/health` is readiness,
`/orders` exercises a controller → service → repository method chain, and
`/error` throws from an application method.

```sh
mvn -q -DskipTests package
java -jar target/jvm-plain-0.1.0.jar
```
