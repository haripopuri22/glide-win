"""Freefall's brain for tests/desktop/bench.ps1 only: `freefall serve` with
the scripted stand-in model allowed outside dry-run, as Freefall's own
scripts/bench_speed.py allows it in its process ("this process drives only
the simulated fixture"). The bench gives this brain no model key, and it
runs only for the bench; glide's shipped brain keeps the rule."""

import sys

from freefall.cli import main
from freefall.server import dispatch

dispatch.SCRIPTED_VENDORS.clear()
sys.exit(main(sys.argv[1:]))
