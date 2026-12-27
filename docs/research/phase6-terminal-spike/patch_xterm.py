"""Apply the research-only xterm 6.0.0 BufferSet fidelity patch.

Run with the path to an unmodified @xterm/xterm/lib/xterm.mjs. The script
asserts the exact upstream snippets so it fails closed on another version.
"""
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
normal_old = "this._normal.x=this._alt.x,this._normal.y=this._alt.y,this._alt.clearAllMarkers(),this._alt.clear(),"
normal_new = "this._alt.clearAllMarkers(),"
alt_old = "this._alt.fillViewportRows(e),this._alt.x=this._normal.x,this._alt.y=this._normal.y,"
alt_new = "this._alt.fillViewportRows(e),"
assert text.count(normal_old) == 1
assert text.count(alt_old) == 1
path.write_text(text.replace(normal_old, normal_new).replace(alt_old, alt_new))
