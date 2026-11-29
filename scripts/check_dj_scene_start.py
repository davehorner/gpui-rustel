"""Compatibility entry point for the corrected non-DJ Studio Apply regression."""
from pathlib import Path
import runpy
runpy.run_path(str(Path(__file__).with_name('check_studio_apply.py')),run_name='__main__')
