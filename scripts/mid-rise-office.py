#!/usr/bin/env python3
"""Writes the Mid-Rise Office package: six floors, an air handler a floor,
24 boxes a floor, a chiller, a boiler.

  python3 scripts/mid-rise-office.py tasks/buildings/mid-rise-office.toml
"""
import sys
FLOORS = 6
out = []
w = out.append
w('''# Mid-Rise Office: six floors of offices, each on its own VAV air handler,
# with one chiller and one boiler for the building. It is here for the
# Bench: 166 controllers is more than anyone reads through one at a time.
# A box is numbered by where it sits along its floor's duct, so its number
# isn't its room's: the room is in the box's description.
# Written by scripts/mid-rise-office.py, and kept as a file like any other
# package.

id = "mid-rise-office"
name = "Mid-Rise Office"
tagline = "Six floors · 6 AHUs with 144 VAVs · chiller + boiler"
description = """
A 120,000 sq ft office building on six floors. Each floor has its own VAV \\
air handler feeding 24 boxes: offices round the outside wall, open office, \\
conference rooms, a break room and the corridor in the core. One chiller \\
and one boiler serve all six air handlers and the boxes' reheat. The lobby \\
has a rooftop unit of its own."""
icon = "building"
area_sqft = 120000
location = "Pittsburgh, PA"
network = 2005
site_instance = 5000

[schedule]
weekday = ["07:00", "18:00"]
hvac_lead_min = 90
profile = "office"
''')
# room number within a floor -> (kind, facing)
ROOMS = (
    [("corner", "east")] + [("office", "north")] * 3 + [("corner", "west")] + [("office", "west")] * 2
    + [("corner", "south")] + [("office", "south")] * 3 + [("corner", "east")] + [("office", "east")] * 2
    + [("conference", "core")] * 2 + [("open", "core")] * 6 + [("break", "core"), ("corridor", "core")]
)
assert len(ROOMS) == 24
KIND = {
    #            name,              sqft, people, exposure, max cfm, min share, extra zone lines
    "corner":     ("Corner Office",   300,  2, 0.9,  450, 0.30, ""),
    "office":     ("Office",          450,  3, 0.5,  500, 0.30, ""),
    "conference": ("Conference Room", 500, 10, 0.05, 700, 0.25, ""),
    "open":       ("Open Office",    2000, 16, 0.05, 1800, 0.30, ""),
    "break":      ("Break Room",      500,  6, 0.05, 900, 0.30, "process_btuh = 2500\n"),
    "corridor":   ("Corridor",       1800,  1, 0.05, 900, 0.30, "plug_w_sqft = 0.1\n"),
}
import random
zones, boxes = [], []
for f in range(1, FLOORS + 1):
    # boxes are numbered along the duct, which isn't the order of the room numbers
    along = list(range(1, len(ROOMS) + 1))
    random.Random(f).shuffle(along)
    for n, (kind, facing) in enumerate(ROOMS, 1):
        name, sqft, people, exposure, cfm, low, extra = KIND[kind]
        room = f"{f}{n:02d}"
        # the top floor has the roof over it
        if f == FLOORS:
            exposure = round(exposure + 0.15, 2)
        w(f'''[[zone]]
id = "room-{room}"
name = "{name} {room}"
area_sqft = {sqft}
people = {people}
exposure = {exposure}
facing = "{facing}"
{extra}''')
        zones.append((f, room))
        boxes.append((f, f"{f}-{along[n - 1]:02d}", f"{name} {room}", room, cfm, int(cfm * low), kind == "conference"))
w('''[[zone]]
id = "lobby"
name = "Lobby"
area_sqft = 2400
height_ft = 18
people = 8
exposure = 0.7
facing = "south"
door_cfm = 600

[[equipment]]
type = "chiller_plant"
id = "CH-1"
description = "Air-cooled chiller and chilled water pump"
tons = 600

[[equipment]]
type = "boiler_plant"
id = "B-1"
description = "Condensing boilers and hot water pump"
mbh = 9000
''')
for f in range(1, FLOORS + 1):
    w(f'''[[equipment]]
type = "ahu"
id = "AHU-{f}"
description = "Air handler, floor {f}"
supply_cfm = 20000
cooling = "chw"
heating = "hw"
chw_plant = "CH-1"
hw_plant = "B-1"
min_oa_pct = 20
''')
for f, box, name, room, cfm, low, co2 in sorted(boxes):
    w(f'''[[equipment]]
type = "vav"
id = "VAV-{box}"
description = "VAV box, {name}"
ahu = "AHU-{f}"
zone = "room-{room}"
max_cfm = {cfm}
min_cfm = {low}
''' + ("co2 = true\n" if co2 else ""))
w('''[[equipment]]
type = "rtu"
id = "RTU-LBY"
description = "Rooftop unit, lobby"
zone = "lobby"
supply_cfm = 3000
cool_tons = 7.5
heat_mbh = 150
min_oa_pct = 20
''')
for f in range(1, FLOORS + 1):
    w(f'''[[equipment]]
type = "exhaust_fan"
id = "EF-{f}"
description = "Restroom exhaust fan, floor {f}"
cfm = 1200
''')
for f in range(1, FLOORS + 1):
    rooms = ", ".join(f'"room-{r}"' for ff, r in zones if ff == f)
    extra = ', "lobby"' if f == 1 else ""
    w(f'''[[equipment]]
type = "lighting"
id = "LTG-{f}"
description = "Lighting relay panel, floor {f}"
zones = [{rooms}{extra}]
''')
w('''[[equipment]]
type = "meter"
id = "EM-1"
description = "Main electric meter"
''')
open(sys.argv[1], "w").write("\n".join(out))
