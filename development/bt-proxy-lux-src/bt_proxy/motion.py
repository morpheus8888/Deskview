# SPDX-License-Identifier: MIT
"""Read only fresh, local onboard-camera motion metadata; never open camera devices."""
from pathlib import Path
import json
import math
import time
STATE = Path('/run/thinksmart-motion/state.json')

def read_motion(path: Path = STATE, now: float | None = None) -> bool | None:
    try:
        value = json.loads(path.read_text())
        updated = float(value['updated'])
        age = (time.monotonic() if now is None else now) - updated
        if not math.isfinite(age) or not 0 <= age < 5 or value.get('available') is not True:
            return None
        motion = value['motion']
        return motion if isinstance(motion, bool) else None
    except (OSError, ValueError, TypeError, KeyError):
        return None
