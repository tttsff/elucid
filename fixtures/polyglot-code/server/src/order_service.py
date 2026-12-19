import json
from pathlib import Path


def parse_order(raw):
    return json.loads(raw)


class OrderRepository:
    def load(self, key):
        return parse_order(key)


def missing_dependency():
    return not_defined()
