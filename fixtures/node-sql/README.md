# node-sql fixture

A small Express + PostgreSQL application with no tracing code. The Node adapter
end-to-end test launches it and expects the request and the `orders` query to
appear in the Story.

```sh
npm ci
DATABASE_URL=postgres://app:app@127.0.0.1/app PORT=8787 npm start
```

The database must already contain `orders(id int, item text)`.
