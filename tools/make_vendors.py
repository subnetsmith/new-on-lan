"""Builds data/vendors.tsv from the IEEE's public MAC address lists.

usage: python tools/make_vendors.py FOLDER
FOLDER holds oui.csv, mam.csv and oui36.csv, from https://standards-oui.ieee.org/
or from the Debian/Ubuntu package ieee-data (/usr/share/ieee-data). If it also holds
oui.txt, which https://github.com/vcrhonek/hwdata refreshes every month, that one wins.
"""
import csv, pathlib, re, sys

folder = pathlib.Path(sys.argv[1])
rows = {}


def add(prefix, maker):
    maker = " ".join(maker.split())
    # these blocks are split up and sold on; mam.csv and oui36.csv say to whom
    if maker and maker != "IEEE Registration Authority":
        rows[prefix.upper()] = maker[:60]


for name in ("oui.csv", "mam.csv", "oui36.csv"):
    with open(folder / name, encoding="utf-8", newline="") as f:
        for row in csv.DictReader(f):
            add(row["Assignment"], row["Organization Name"])
if (folder / "oui.txt").exists():
    text = (folder / "oui.txt").read_text(encoding="utf-8")
    for prefix, maker in re.findall(r"^(\S\S-\S\S-\S\S)\s+\(hex\)\s+(.*)$", text, re.M):
        add(prefix.replace("-", ""), maker)
out = pathlib.Path(__file__).parent.parent / "data" / "vendors.tsv"
out.write_text("".join(f"{k}\t{v}\n" for k, v in sorted(rows.items())), encoding="utf-8", newline="\n")
print(len(rows), "prefixes")
