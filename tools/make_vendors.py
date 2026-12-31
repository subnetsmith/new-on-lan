"""Builds data/vendors.tsv from the IEEE's public MAC address lists.

usage: python tools/make_vendors.py FOLDER
FOLDER holds oui.csv, mam.csv and oui36.csv, from https://standards-oui.ieee.org/
or from the Debian/Ubuntu package ieee-data (/usr/share/ieee-data).
"""
import csv, pathlib, sys

rows = {}
for name in ("oui.csv", "mam.csv", "oui36.csv"):
    with open(pathlib.Path(sys.argv[1]) / name, encoding="utf-8", newline="") as f:
        for row in csv.DictReader(f):
            maker = " ".join(row["Organization Name"].split())
            # these blocks are split up and sold on; mam.csv and oui36.csv say to whom
            if maker and maker != "IEEE Registration Authority":
                rows[row["Assignment"].upper()] = maker[:60]
out = pathlib.Path(__file__).parent.parent / "data" / "vendors.tsv"
out.write_text("".join(f"{k}\t{v}\n" for k, v in sorted(rows.items())), encoding="utf-8", newline="\n")
print(len(rows), "prefixes")
