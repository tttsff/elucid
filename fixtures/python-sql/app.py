"""Framework fixture with no Elucid tracing code.

Elucid's Python adapter records the request and the SQLite call without
anything in this file.
"""

import os
import sqlite3

from flask import Flask, jsonify

app = Flask(__name__)
DATABASE = os.environ.get("PYTHON_SQL_DB", os.path.join(os.path.dirname(__file__), "orders.db"))


def connect():
    connection = sqlite3.connect(DATABASE)
    connection.row_factory = sqlite3.Row
    return connection


def seed():
    with connect() as connection:
        cursor = connection.cursor()
        cursor.execute(
            "CREATE TABLE IF NOT EXISTS orders (id INTEGER PRIMARY KEY, item TEXT NOT NULL)"
        )
        cursor.execute("INSERT OR IGNORE INTO orders (id, item) VALUES (1, 'Espresso')")
        cursor.close()


@app.get("/")
def index():
    return "python-sql"


@app.get("/health")
def health():
    return "ok"


@app.get("/orders/<int:order_id>")
def order(order_id):
    with connect() as connection:
        cursor = connection.cursor()
        row = cursor.execute(
            "SELECT id, item FROM orders WHERE id = ?", (order_id,)
        ).fetchone()
        cursor.close()
    return jsonify(dict(row) if row else None)


@app.get("/error")
def error():
    try:
        with connect() as connection:
            cursor = connection.cursor()
            cursor.execute("SELECT * FROM missing WHERE secret = 'hunter2'")
            cursor.close()
        return jsonify({"ok": True})
    except sqlite3.Error as exc:
        return jsonify({"error": str(exc)}), 500


if __name__ == "__main__":
    seed()
    app.run(
        host="127.0.0.1",
        port=int(os.environ["PORT"]),
        use_reloader=False,
    )
