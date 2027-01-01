"""Elucid Python tracing agent.

Loaded by bootstrap/sitecustomize.py. Every failure is reported on stderr and
the application keeps running without tracing.
"""

import json
import os
import sys
import urllib.request

AGENT_ID = "engine-python"
AGENT_VERSION = "0.1.0"
PROTOCOL_VERSION = 1
_STARTED = False

_TOOL_NAMES = {
    "pip",
    "pip3",
    "pytest",
    "py.test",
    "easy_install",
    "wheel",
    "tox",
    "nox",
    "uv",
    "poetry",
    "pipenv",
}


def _warn(message):
    try:
        sys.stderr.write("[elucid-python] %s\n" % message)
    except Exception:
        pass


def _realpath(value):
    try:
        return os.path.realpath(value)
    except Exception:
        return os.path.abspath(value)


def _inside(child, parent):
    try:
        return os.path.commonpath([child, parent]) == parent
    except Exception:
        return False


def _should_trace(project_root):
    args = sys.argv
    if not args:
        return False
    if "-c" in args[1:]:
        return False
    entry = args[0] if args[0] else ""
    name = os.path.basename(entry).lower()
    if name.endswith(".exe"):
        name = name[:-4]
    if name in _TOOL_NAMES or name.startswith("pip"):
        return False
    if len(args) >= 3 and args[1] == "-m" and args[2].split(".")[0] in _TOOL_NAMES:
        return False
    if entry and os.path.isfile(entry):
        resolved = _realpath(entry)
        if _inside(resolved, project_root):
            return True
        # Console scripts such as flask live in the project virtualenv.
        if name in {"flask", "uvicorn", "gunicorn", "django-admin"}:
            return _inside(_realpath(os.getcwd()), project_root)
        return False
    # `python -m flask` and similar module launches.
    if len(args) >= 3 and args[1] == "-m":
        return _inside(_realpath(os.getcwd()), project_root)
    return _inside(_realpath(os.getcwd()), project_root)


def _announce(endpoint, token):
    if not endpoint or not token:
        return
    try:
        from urllib.parse import urlparse

        host = urlparse(endpoint).hostname
    except Exception:
        return
    if host not in {"127.0.0.1", "localhost", "::1"}:
        return
    body = json.dumps(
        {
            "agentId": AGENT_ID,
            "agentVersion": AGENT_VERSION,
            "protocolVersion": PROTOCOL_VERSION,
            "pid": os.getpid(),
            "attributes": {"vendor": "engine", "instrumentation": "python"},
        }
    ).encode()
    request = urllib.request.Request(
        endpoint,
        data=body,
        method="POST",
        headers={
            "content-type": "application/json",
            "authorization": "Bearer %s" % token,
        },
    )
    try:
        urllib.request.urlopen(request, timeout=2).read()
    except Exception:
        pass


class _AliasExporter:
    """Copy current semantic-convention attributes onto the names Elucid stores."""

    _ALIASES = (
        ("db.query.text", "db.statement"),
        ("db.system.name", "db.system"),
        ("db.operation.name", "db.operation"),
        ("http.request.method", "http.method"),
        ("http.response.status_code", "http.status_code"),
        ("url.full", "http.url"),
    )

    def __init__(self, inner):
        self._inner = inner

    def export(self, spans):
        for span in spans:
            attributes = getattr(span, "_attributes", None)
            if attributes is None:
                continue
            try:
                for source, target in self._ALIASES:
                    if source in attributes and target not in attributes:
                        attributes[target] = attributes[source]
            except Exception:
                pass
        return self._inner.export(spans)

    def shutdown(self):
        return self._inner.shutdown()

    def force_flush(self, timeout_millis=30000):
        return self._inner.force_flush(timeout_millis)


def start():
    global _STARTED
    if _STARTED:
        return
    _STARTED = True
    env = os.environ
    if env.get("ENGINE_PYTHON_TRACING") == "off":
        return
    endpoint = env.get("ENGINE_OTLP_ENDPOINT")
    token = env.get("ENGINE_OTLP_TOKEN")
    if not endpoint or not token:
        return
    project_root = _realpath(env.get("ENGINE_PROJECT_ROOT") or os.getcwd())
    if not _should_trace(project_root):
        return

    from opentelemetry import trace
    from opentelemetry.exporter.otlp.proto.http.trace_exporter import OTLPSpanExporter
    from opentelemetry.instrumentation.flask import FlaskInstrumentor
    from opentelemetry.instrumentation.sqlite3 import SQLite3Instrumentor
    from opentelemetry.sdk.resources import Resource
    from opentelemetry.sdk.trace import TracerProvider
    from opentelemetry.sdk.trace.export import SimpleSpanProcessor

    service = env.get("ENGINE_PYTHON_SERVICE_NAME") or os.path.basename(project_root) or "python"
    resource = Resource.create(
        {
            "service.name": service,
            "engine.session.id": env.get("ENGINE_SESSION_ID") or "",
            "engine.adapter.id": "python",
            "engine.adapter.version": AGENT_VERSION,
            "engine.agent.id": AGENT_ID,
            "engine.agent.version": AGENT_VERSION,
        }
    )
    provider = TracerProvider(resource=resource)
    exporter = OTLPSpanExporter(
        endpoint=endpoint,
        headers={"authorization": "Bearer %s" % token},
        timeout=5,
    )
    provider.add_span_processor(SimpleSpanProcessor(_AliasExporter(exporter)))
    trace.set_tracer_provider(provider)
    FlaskInstrumentor().instrument()
    SQLite3Instrumentor().instrument()
    _announce(env.get("ENGINE_AGENT_ENDPOINT"), env.get("ENGINE_AGENT_TOKEN"))
