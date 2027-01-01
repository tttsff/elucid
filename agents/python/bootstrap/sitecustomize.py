"""Elucid Python bootstrap.

Elucid prepends this directory to PYTHONPATH so CPython imports it during
startup. The first thing this file does is restore the project's original
PYTHONPATH. The bundled packages are then appended to this process only.
Child processes therefore do not inherit the agent directory, and a missing
or broken agent never stops the application.
"""

import os
import sys


def _restore_pythonpath():
    original = os.environ.pop("ENGINE_PYTHONPATH", None)
    if original:
        os.environ["PYTHONPATH"] = original
    else:
        os.environ.pop("PYTHONPATH", None)
    bootstrap = os.path.dirname(os.path.abspath(__file__))
    sys.path[:] = [entry for entry in sys.path if os.path.abspath(entry or os.curdir) != bootstrap]


def _start():
    if os.environ.get("ENGINE_PYTHON_TRACING") == "off":
        return
    agent = os.environ.get("ENGINE_PYTHON_AGENT")
    packages = os.environ.get("ENGINE_PYTHON_PACKAGES")
    if not agent or not packages:
        return
    register = os.path.join(agent, "elucid_python_register.py")
    if not os.path.isfile(register) or not os.path.isdir(packages):
        return
    # Append so the project's own packages keep precedence over the bundle.
    if packages not in sys.path:
        sys.path.append(packages)
    if agent not in sys.path:
        sys.path.append(agent)
    import elucid_python_register

    elucid_python_register.start()


try:
    _restore_pythonpath()
    _start()
except Exception as error:
    try:
        sys.stderr.write("[elucid-python] tracing disabled: %s\n" % error)
    except Exception:
        pass
