"""Render Frame's Retina installer art using the Rust resvg renderer."""
from pathlib import Path
import sys
import resvg_py
from xml.sax.saxutils import escape

version, destination = sys.argv[1:]
art = Path(__file__).with_name("background.svg").read_text()
Path(destination).write_bytes(resvg_py.svg_to_bytes(svg_string=art.replace("VERSION", escape(version))))
