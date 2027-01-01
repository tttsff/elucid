# python-sql

Flask app with a SQLite query and no tracing code. Used by
`crates/engine/tests/python_adapter.rs`.

```sh
python3 -m venv .venv
.venv/bin/pip install -r requirements.txt
PORT=8080 .venv/bin/python app.py
```
